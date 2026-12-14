// Turns raw D1 rows into the board the page renders.
import { ENGINES } from './results.mjs';

export function combine(statuses) {
  const known = new Set(statuses.filter((s) => s !== 'unknown'));
  if (known.size === 0) return 'unknown';
  return known.size === 1 ? [...known][0] : 'partial';
}

// Oldest first: by date, then by ingest order.
const chronological = (a, b) => a.checked_at.localeCompare(b.checked_at) || a.id - b.id;

// The latest observation for each (engine, env). An 'unknown' engine entry is
// retired once a named engine reports later in the same env.
function currentResults(history) {
  const latest = new Map();
  for (const r of history) {
    if (r.engine !== 'unknown') latest.delete(JSON.stringify(['unknown', r.env]));
    latest.set(JSON.stringify([r.engine, r.env]), r);
  }
  return [...latest.values()].sort(chronological);
}

function timingOf(current) {
  const timed = current.filter((r) => r.run_seconds !== null);
  const r = timed.findLast((x) => x.native_seconds !== null) ?? timed.at(-1);
  if (!r) return null;
  const ratio = r.native_seconds > 0 ? r.run_seconds / r.native_seconds : null;
  return { run_seconds: r.run_seconds, native_seconds: r.native_seconds, ratio, engine: r.engine };
}

export function buildBoard(workloads, results) {
  const parsed = results.map((r) => ({ ...r, prs: JSON.parse(r.prs) })).sort(chronological);
  return [...workloads]
    .sort((a, b) => a.position - b.position || a.name.localeCompare(b.name))
    .map((w) => {
      const history = parsed.filter((r) => r.workload === w.slug);
      const current = currentResults(history);
      const prs = new Map(history.flatMap((r) => r.prs).map((p) => [p.number, p]));
      return {
        ...w,
        status: combine(current.map((r) => r.status)),
        engines: ENGINES.map((engine) => ({ engine, rows: current.filter((r) => r.engine === engine) }))
          .filter((e) => e.rows.length)
          .map((e) => ({ engine: e.engine, status: combine(e.rows.map((r) => r.status)) })),
        checked_at: history.at(-1)?.checked_at ?? null,
        timing: timingOf(current),
        prs: [...prs.values()].sort((a, b) => a.number - b.number),
        current,
        history,
      };
    });
}
