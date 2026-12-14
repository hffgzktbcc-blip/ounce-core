#!/usr/bin/env node
// Load a results JSON file (format in README.md) into D1 through wrangler.
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { toSql } from '../src/results.mjs';

const USAGE = 'usage: node scripts/ingest.mjs <results.json> (--local | --remote | --sql)';
const flags = process.argv.slice(2).filter((a) => a.startsWith('--'));
const files = process.argv.slice(2).filter((a) => !a.startsWith('--'));
if (files.length !== 1 || flags.length !== 1 || !['--local', '--remote', '--sql'].includes(flags[0])) {
  console.error(USAGE);
  process.exit(2);
}

let sql;
try {
  sql = toSql(JSON.parse(readFileSync(files[0], 'utf8')));
} catch (error) {
  console.error(error.message);
  process.exit(1);
}

if (flags[0] === '--sql') {
  process.stdout.write(sql);
} else {
  const dir = mkdtempSync(join(tmpdir(), 'whatruns-'));
  const file = join(dir, 'ingest.sql');
  writeFileSync(file, sql);
  const { status } = spawnSync('npx', ['wrangler', 'd1', 'execute', 'whatruns', flags[0], '--yes', `--file=${file}`], {
    cwd: fileURLToPath(new URL('..', import.meta.url)),
    stdio: 'inherit',
  });
  rmSync(dir, { recursive: true, force: true });
  process.exit(status ?? 1);
}
