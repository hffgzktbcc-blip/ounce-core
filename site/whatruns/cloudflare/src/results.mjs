// The results file format (see README.md): validation and SQL generation.
export const STATUSES = ['runs', 'partial', 'fails', 'unknown'];
export const ENGINES = ['interpreter', 'tier3', 'native-jit', 'unknown'];

const isText = (v) => typeof v === 'string' && v.length > 0 && !v.includes('\0');
const optText = (v) => v === undefined || v === null || (typeof v === 'string' && !v.includes('\0'));
const optNumber = (v) => v === undefined || v === null || (Number.isFinite(v) && v >= 0);
const isDate = (v) =>
  typeof v === 'string' && /^\d{4}-\d{2}-\d{2}(T\d{2}:\d{2}(:\d{2})?Z)?$/.test(v) && !Number.isNaN(Date.parse(v));
const isPr = (p) => p && Number.isInteger(p.number) && p.number > 0 && ['open', 'merged', 'closed'].includes(p.state);

const WORKLOAD_FIELDS = {
  slug: (v) => typeof v === 'string' && /^[a-z0-9][a-z0-9-]*$/.test(v),
  name: isText,
  category: isText,
  position: (v) => v === undefined || Number.isInteger(v),
  description: optText,
};
const RESULT_FIELDS = {
  workload: isText,
  engine: (v) => ENGINES.includes(v),
  status: (v) => STATUSES.includes(v),
  checked_at: isDate,
  env: isText,
  source: isText,
  version: optText,
  commit: (v) => v === undefined || v === null || /^[0-9a-f]{7,40}$/.test(v),
  run_seconds: optNumber,
  native_seconds: optNumber,
  instructions: (v) => v === undefined || v === null || (Number.isSafeInteger(v) && v >= 0),
  prs: (v) => v === undefined || (Array.isArray(v) && v.every(isPr)),
  notes: optText,
};

function check(item, fields, where, errors) {
  if (!item || typeof item !== 'object') return errors.push(`${where}: not an object`);
  for (const key of Object.keys(item)) if (!(key in fields)) errors.push(`${where}.${key}: unknown field`);
  for (const [key, ok] of Object.entries(fields)) if (!ok(item[key])) errors.push(`${where}.${key}: invalid or missing`);
}

export function validate(doc) {
  const errors = [];
  if (!doc || typeof doc !== 'object') return ['document: not an object'];
  if (doc.schema !== 1) errors.push('schema: must be 1');
  if (doc.workloads !== undefined && !Array.isArray(doc.workloads)) errors.push('workloads: not an array');
  else (doc.workloads ?? []).forEach((w, i) => check(w, WORKLOAD_FIELDS, `workloads[${i}]`, errors));
  if (!Array.isArray(doc.results)) errors.push('results: not an array');
  else doc.results.forEach((r, i) => check(r, RESULT_FIELDS, `results[${i}]`, errors));
  return errors;
}

const quote = (v) => {
  if (v === undefined || v === null) return 'NULL';
  if (typeof v === 'number') return String(v);
  return `'${v.replaceAll("'", "''")}'`;
};

function upsert(table, row, key) {
  const columns = Object.keys(row);
  const updates = columns.filter((c) => !key.includes(c)).map((c) => `${c}=excluded.${c}`);
  return `INSERT INTO ${table} (${columns.join(',')}) VALUES (${columns.map((c) => quote(row[c])).join(',')}) ` +
    `ON CONFLICT (${key.join(',')}) DO UPDATE SET ${updates.join(',')};`;
}

export function toSql(doc) {
  const errors = validate(doc);
  if (errors.length) throw new Error(`invalid results file:\n${errors.join('\n')}`);
  const workloads = (doc.workloads ?? []).map((w) =>
    upsert('workloads', {
      slug: w.slug, name: w.name, category: w.category, position: w.position ?? 1000, description: w.description ?? '',
    }, ['slug']));
  const results = doc.results.map((r) =>
    upsert('results', {
      workload: r.workload, engine: r.engine, status: r.status, checked_at: r.checked_at, env: r.env,
      commit_sha: r.commit ?? '', version: r.version ?? '', run_seconds: r.run_seconds, native_seconds: r.native_seconds,
      instructions: r.instructions, prs: JSON.stringify(r.prs ?? []), source: r.source, notes: r.notes ?? '',
    }, ['workload', 'engine', 'env', 'commit_sha', 'checked_at']));
  return [...workloads, ...results].join('\n') + '\n';
}
