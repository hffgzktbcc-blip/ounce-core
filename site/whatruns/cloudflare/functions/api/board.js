// GET /api/board: read-only. Data is written only through scripts/ingest.mjs.
import { buildBoard } from '../../src/board.mjs';

export async function onRequestGet({ env }) {
  const [workloads, results] = await env.DB.batch([
    env.DB.prepare('SELECT * FROM workloads'),
    env.DB.prepare('SELECT * FROM results'),
  ]);
  return Response.json(
    { workloads: buildBoard(workloads.results, results.results) },
    { headers: { 'cache-control': 'public, max-age=300', 'x-content-type-options': 'nosniff' } },
  );
}
