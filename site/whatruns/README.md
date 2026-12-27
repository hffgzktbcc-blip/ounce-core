# What runs on ounce-core

The board is not published. The static copy that GitHub Pages served at `/whatruns/` was removed on
27 Dec 2026: its rows dated from 7 to 15 December and showed things as failing that now work. For what
works today, read [What works today](../../docs/WHAT_WORKS_TODAY.md). The original Cloudflare Pages + D1
project is kept under `cloudflare/`; deploying it is the owner's call, and its page files
(`index.html`, `app.js`, `style.css`) are in git history. The text below describes the original project.

A small public board of real AArch64 Linux workloads on [ounce-core](https://github.com/hffgzktbcc-blip/ounce-core):
status, engine, commit, run time against native AArch64, the PRs that made it work, last check, and history.

Static page (`public/`) and one Pages Function (`functions/api/board.js`, `GET /api/board`) over D1. Fits
Cloudflare's free plan. No cookies, analytics, external fonts or third-party requests. There is no write
endpoint: data goes in only through `scripts/ingest.mjs`, using your own Cloudflare credentials.

## Run locally

Needs Node 22.5 or newer. Nothing here needs a Cloudflare account. From `cloudflare/`:

```sh
npm install
npm run db:migrate   # local D1 under .wrangler/
npm run db:seed      # loads data/seed.json; safe to repeat
npm run dev          # wrangler pages dev, http://localhost:8788
npm test
```

## Results file format

```json
{
  "schema": 1,
  "workloads": [
    { "slug": "sqlite-100k", "name": "SQLite 100k rows", "category": "Database", "position": 40, "description": "…" }
  ],
  "results": [
    {
      "workload": "sqlite-100k",
      "engine": "native-jit",
      "status": "runs",
      "checked_at": "2026-12-07",
      "env": "GitHub ubuntu-24.04-arm runner",
      "source": "https://github.com/OWNER/REPO/actions/runs/123",
      "version": "1.0.1",
      "commit": "0bce1ce",
      "run_seconds": 3.2,
      "native_seconds": 0.4,
      "instructions": 616000000,
      "prs": [{ "number": 925, "state": "open" }],
      "notes": "Output matches native."
    }
  ]
}
```

`workloads` is optional once a workload exists. A result for a slug that does not exist is rejected.

| Field | Required | Values |
|---|---|---|
| `workload` | yes | a workload `slug` (lower case, digits, hyphens) |
| `engine` | yes | `interpreter`, `tier3`, `native-jit` (Tier-4), `unknown` |
| `status` | yes | `runs`, `partial`, `fails`, `unknown` |
| `checked_at` | yes | `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SSZ` (UTC). Use one style consistently |
| `env` | yes | the userland and host; keep the string stable between runs |
| `source` | yes | evidence: an `https://` URL, or a short description |
| `version`, `commit` | no | crate version; 7–40 hex characters |
| `run_seconds`, `native_seconds` | no | wall time. The ratio is shown only when both are present |
| `instructions` | no | guest instructions, exact integer |
| `prs` | no | `{ "number", "state": "open" \| "merged" \| "closed" }` |
| `notes` | no | one or two plain sentences |

Omit what you do not know. Do not enter estimates. Unknown fields are rejected.

**Identity.** A result is keyed by `workload`, `engine`, `env`, `commit`, `checked_at`. Loading the same key
again updates it.

**Board rules.** The current state is the latest result for each (`engine`, `env`), by `checked_at` and then
ingest order. An `unknown`-engine result stops counting once a named engine reports later in the same `env`.
A row is `runs` or `fails` if all current results agree, `partial` if they differ, `unknown` if none is known.
PR states are stored as ingested; they do not refresh from GitHub.

## Ingest

```sh
node scripts/ingest.mjs results.json --local    # local D1
node scripts/ingest.mjs results.json --remote   # deployed D1
node scripts/ingest.mjs results.json --sql      # print the SQL, touch nothing
```

For CI later: set `CLOUDFLARE_API_TOKEN` (D1 edit permission only) and `CLOUDFLARE_ACCOUNT_ID` as secrets,
and run the `--remote` form. Do not expose them to workflows triggered by pull requests from forks.

## Deploy (not done yet; needs the owner's OK, because it publishes)

```sh
npx wrangler login
npx wrangler d1 create whatruns
# put the printed database_id into wrangler.jsonc
npx wrangler d1 migrations apply whatruns --remote
node scripts/ingest.mjs data/seed.json --remote
npx wrangler pages project create ounce-whatruns --production-branch main
npx wrangler pages deploy --branch main
```

Check the PR states and re-run results before publishing: the seed is a snapshot of 2026-12-07.

## About the seed data

`data/seed.json` was transcribed by hand on 2026-12-07 from ounce-core PR descriptions (#908–#926), two
`ubuntu-24.04-arm` CI runs, and local session logs. The workloads were **not** re-run for this board.

- The fixing PRs were all open, not merged. The two branch stacks (`sci/*` and `maturity/*`) are separate, so
  no single commit is known to give every green row.
- No native run times are recorded, so no ratio is shown.
- Only some results were compared with real hardware; each row's notes say how it was checked.
- All entries carry the same date; their order in the file follows the order of the branch stacks.
