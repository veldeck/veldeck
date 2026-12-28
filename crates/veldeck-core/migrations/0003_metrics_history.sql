CREATE TABLE IF NOT EXISTS node_metrics_history (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    node_id         TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    ts_ms           INTEGER NOT NULL,
    cpu_pct         REAL NOT NULL,
    cpu_iowait_pct  REAL NOT NULL DEFAULT 0,
    mem_pct         REAL NOT NULL,
    mem_used_bytes  INTEGER NOT NULL,
    mem_total_bytes INTEGER NOT NULL,
    load_1m         REAL NOT NULL,
    net_rx_bps      REAL NOT NULL DEFAULT 0,
    net_tx_bps      REAL NOT NULL DEFAULT 0,
    disk_read_bps   REAL NOT NULL DEFAULT 0,
    disk_write_bps  REAL NOT NULL DEFAULT 0,
    tcp_established INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_metrics_history_node_ts ON node_metrics_history(node_id, ts_ms DESC);
