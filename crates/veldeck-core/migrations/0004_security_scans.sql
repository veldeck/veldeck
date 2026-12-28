CREATE TABLE IF NOT EXISTS security_scan_runs (
    id              TEXT PRIMARY KEY,
    node_id         TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    task_id         TEXT,
    engine          TEXT NOT NULL,
    target_path     TEXT NOT NULL,
    status          TEXT NOT NULL CHECK (status IN ('running', 'clean', 'infected', 'error')),
    scanned_files   INTEGER NOT NULL DEFAULT 0,
    infected_count  INTEGER NOT NULL DEFAULT 0,
    threats_json    TEXT NOT NULL DEFAULT '[]',
    summary         TEXT,
    started_at      INTEGER NOT NULL,
    finished_at     INTEGER
);
CREATE INDEX IF NOT EXISTS idx_security_scans_node_time ON security_scan_runs(node_id, started_at DESC);
