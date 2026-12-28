CREATE TABLE IF NOT EXISTS async_tasks (
    id          TEXT PRIMARY KEY,
    node_id     TEXT REFERENCES nodes(id) ON DELETE SET NULL,
    actor_id    TEXT REFERENCES users(id) ON DELETE SET NULL,
    category    TEXT NOT NULL,
    title       TEXT NOT NULL,
    target      TEXT,
    status      TEXT NOT NULL CHECK (status IN ('running', 'success', 'error')),
    summary     TEXT,
    log_text    TEXT NOT NULL DEFAULT '',
    error       TEXT,
    created_at  INTEGER NOT NULL,
    finished_at INTEGER
);
CREATE INDEX IF NOT EXISTS idx_async_tasks_created ON async_tasks(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_async_tasks_node_created ON async_tasks(node_id, created_at DESC);
