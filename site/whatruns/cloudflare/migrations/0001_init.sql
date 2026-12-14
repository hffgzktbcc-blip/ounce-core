CREATE TABLE workloads (
  slug        TEXT PRIMARY KEY,
  name        TEXT NOT NULL,
  category    TEXT NOT NULL,
  position    INTEGER NOT NULL DEFAULT 1000,
  description TEXT NOT NULL DEFAULT ''
);

-- One row per observation. Re-ingesting the same key updates it in place.
CREATE TABLE results (
  id             INTEGER PRIMARY KEY AUTOINCREMENT,
  workload       TEXT NOT NULL REFERENCES workloads(slug),
  engine         TEXT NOT NULL CHECK (engine IN ('interpreter','tier3','native-jit','unknown')),
  status         TEXT NOT NULL CHECK (status IN ('runs','partial','fails','unknown')),
  checked_at     TEXT NOT NULL,
  env            TEXT NOT NULL,
  commit_sha     TEXT NOT NULL DEFAULT '',
  version        TEXT NOT NULL DEFAULT '',
  run_seconds    REAL,
  native_seconds REAL,
  instructions   INTEGER,
  prs            TEXT NOT NULL DEFAULT '[]',
  source         TEXT NOT NULL,
  notes          TEXT NOT NULL DEFAULT '',
  UNIQUE (workload, engine, env, commit_sha, checked_at)
);
