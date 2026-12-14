import { describe, it, expect } from 'vitest';
import { combine, buildBoard } from '../src/board.mjs';

const r = (o) => ({
  id: 1, workload: 'w', engine: 'interpreter', status: 'runs', checked_at: '2026-01-01',
  env: 'a', commit_sha: 'abc1234', version: '1.0.1', prs: '[]', run_seconds: null, native_seconds: null, ...o,
});
const w = [{ slug: 'w', name: 'W', category: 'c', position: 1, description: '' }];
const build = (rows) => buildBoard(w, rows)[0];

describe('combine', () => {
  it('is unknown with nothing known', () => {
    expect(combine([])).toBe('unknown');
    expect(combine(['unknown'])).toBe('unknown');
  });
  it('keeps a unanimous status and ignores unknown', () => {
    expect(combine(['runs', 'unknown'])).toBe('runs');
    expect(combine(['fails', 'fails'])).toBe('fails');
  });
  it('is partial for any mix', () => {
    expect(combine(['runs', 'fails'])).toBe('partial');
    expect(combine(['runs', 'partial'])).toBe('partial');
  });
});

describe('buildBoard', () => {
  it('shows a workload with no results as unknown', () => {
    expect(build([])).toMatchObject({ status: 'unknown', checked_at: null, engines: [], history: [] });
  });
  it('lets a later result replace an earlier one for the same engine and env', () => {
    const row = build([r({ id: 1, status: 'fails' }), r({ id: 2, commit_sha: 'def5678' })]);
    expect(row.status).toBe('runs');
    expect(row.history).toHaveLength(2);
    expect(row.current.map((c) => c.commit_sha)).toEqual(['def5678']);
  });
  it('orders by date before ingest order', () => {
    const row = build([r({ id: 9, status: 'fails' }), r({ id: 2, checked_at: '2026-02-01' })]);
    expect(row.status).toBe('runs');
    expect(row.checked_at).toBe('2026-02-01');
  });
  it('keeps environments apart, so a failure in one makes the row partial', () => {
    expect(build([r({}), r({ id: 2, env: 'b', status: 'fails' })]).status).toBe('partial');
  });
  it('retires an unknown-engine result once a named engine reports later in that env', () => {
    const row = build([r({ engine: 'unknown', status: 'fails' }), r({ id: 2, engine: 'native-jit' })]);
    expect(row.status).toBe('runs');
    expect(row.engines).toEqual([{ engine: 'native-jit', status: 'runs' }]);
  });
  it('parses PRs, removes duplicates and sorts them', () => {
    const row = build([
      r({ prs: '[{"number":9,"state":"open"}]' }),
      r({ id: 2, env: 'b', prs: '[{"number":3,"state":"open"},{"number":9,"state":"merged"}]' }),
    ]);
    expect(row.prs).toEqual([{ number: 3, state: 'open' }, { number: 9, state: 'merged' }]);
  });
  it('gives a ratio only when both times are known', () => {
    expect(build([r({ run_seconds: 10 })]).timing).toEqual({ run_seconds: 10, native_seconds: null, ratio: null, engine: 'interpreter' });
    expect(build([r({ run_seconds: 10, native_seconds: 2 })]).timing.ratio).toBe(5);
    expect(build([r({})]).timing).toBeNull();
  });
});
