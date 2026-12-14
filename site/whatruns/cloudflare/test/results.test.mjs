import { describe, it, expect } from 'vitest';
import { DatabaseSync } from 'node:sqlite';
import { readFileSync, readdirSync } from 'node:fs';
import { validate, toSql } from '../src/results.mjs';
import { buildBoard } from '../src/board.mjs';

const result = (o = {}) => ({ workload: 'w', engine: 'interpreter', status: 'runs', checked_at: '2026-01-01', env: 'e', source: 's', ...o });
const doc = (o = {}, extra = {}) => ({ schema: 1, workloads: [{ slug: 'w', name: "O'Brien", category: 'c', position: 1 }], results: [result(o)], ...extra });

function db() {
  const d = new DatabaseSync(':memory:');
  const dir = new URL('../migrations/', import.meta.url);
  for (const f of readdirSync(dir).sort()) d.exec(readFileSync(new URL(f, dir), 'utf8'));
  d.exec('PRAGMA foreign_keys = ON');
  return d;
}

describe('validate', () => {
  it('accepts a minimal document', () => expect(validate(doc())).toEqual([]));
  it('accepts results without a workloads list', () => expect(validate({ schema: 1, results: [result()] })).toEqual([]));
  it.each([
    [{ status: 'passes' }, 'status'],
    [{ engine: 'jit' }, 'engine'],
    [{ checked_at: 'yesterday' }, 'checked_at'],
    [{ env: '' }, 'env'],
    [{ source: undefined }, 'source'],
    [{ run_seconds: -1 }, 'run_seconds'],
    [{ native_seconds: '2' }, 'native_seconds'],
    [{ instructions: 1.5 }, 'instructions'],
    [{ commit: 'not-hex' }, 'commit'],
    [{ prs: [{ number: 0, state: 'open' }] }, 'prs'],
    [{ prs: [{ number: 1, state: 'draft' }] }, 'prs'],
    [{ run_secs: 1 }, 'run_secs'],
  ])('rejects %o', (bad, field) => expect(validate(doc(bad)).join()).toContain(field));
  it('rejects a wrong schema and a non-object', () => {
    expect(validate({ ...doc(), schema: 2 })).not.toEqual([]);
    expect(validate(null)).not.toEqual([]);
  });
});

describe('toSql against the real migrations', () => {
  it('escapes quotes and is idempotent', () => {
    const d = db();
    const input = doc({ notes: "it's'); DROP TABLE results;--" });
    d.exec(toSql(input));
    d.exec(toSql(input));
    expect(d.prepare('SELECT count(*) n FROM results').get().n).toBe(1);
    expect(d.prepare('SELECT name FROM workloads').get().name).toBe("O'Brien");
    expect(d.prepare('SELECT notes FROM results').get().notes).toBe(input.results[0].notes);
  });
  it('updates a re-ingested result in place', () => {
    const d = db();
    d.exec(toSql(doc()));
    d.exec(toSql(doc({ status: 'fails' })));
    expect(d.prepare('SELECT status FROM results').all()).toEqual([{ status: 'fails' }]);
  });
  it('rejects a result for a workload that does not exist', () => {
    expect(() => db().exec(toSql(doc({ workload: 'nope' })))).toThrow(/FOREIGN KEY/);
  });
  it('throws on an invalid document', () => expect(() => toSql(doc({ status: 'x' }))).toThrow(/status/));
});

describe('seed data', () => {
  const seed = JSON.parse(readFileSync(new URL('../data/seed.json', import.meta.url), 'utf8'));
  it('is valid, loads, and covers every workload', () => {
    expect(validate(seed)).toEqual([]);
    const d = db();
    d.exec(toSql(seed));
    const rows = buildBoard(d.prepare('SELECT * FROM workloads').all(), d.prepare('SELECT * FROM results').all());
    expect(rows.length).toBe(seed.workloads.length);
    expect(rows.every((x) => x.history.length > 0)).toBe(true);
  });
  it('claims no native timing, since none is recorded', () => {
    expect(seed.results.some((x) => x.native_seconds != null)).toBe(false);
  });
});
