CREATE TABLE IF NOT EXISTS users (
    id            TEXT PRIMARY KEY,
    username      TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    role          TEXT NOT NULL CHECK (role IN ('admin', 'operator', 'viewer')),
    created_at    INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS sessions (
    id         TEXT PRIMARY KEY,
    user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_sessions_expires_at ON sessions(expires_at);

CREATE TABLE IF NOT EXISTS nodes (
    id               TEXT PRIMARY KEY,
    name             TEXT NOT NULL,
    transport_mode   TEXT NOT NULL CHECK (transport_mode IN ('agent', 'ssh')),
    status           TEXT NOT NULL CHECK (status IN ('online', 'offline', 'degraded')) DEFAULT 'offline',
    capability_mode  TEXT NOT NULL CHECK (capability_mode IN ('observer', 'container', 'full')) DEFAULT 'observer',
    agent_ed25519_pk TEXT UNIQUE,
    ssh_host         TEXT,
    ssh_port         INTEGER DEFAULT 22,
    ssh_user         TEXT,
    ssh_host_key_fp  TEXT,
    os_info          TEXT,
    agent_version    TEXT,
    last_seen_at     INTEGER,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL,
    CHECK (
        (transport_mode = 'agent' AND agent_ed25519_pk IS NOT NULL) OR
        (transport_mode = 'ssh' AND ssh_host IS NOT NULL AND ssh_user IS NOT NULL)
    )
);
CREATE INDEX IF NOT EXISTS idx_nodes_status_mode ON nodes(status, transport_mode);

CREATE TABLE IF NOT EXISTS ssh_credentials (
    node_id          TEXT PRIMARY KEY REFERENCES nodes(id) ON DELETE CASCADE,
    auth_type        TEXT NOT NULL CHECK (auth_type IN ('private_key', 'password')),
    encrypted_secret BLOB NOT NULL,
    nonce            BLOB NOT NULL,
    updated_at       INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS enrollment_tokens (
    id               TEXT PRIMARY KEY,
    token_hash       TEXT NOT NULL UNIQUE,
    label            TEXT,
    created_by       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at       INTEGER NOT NULL,
    consumed_at      INTEGER,
    consumed_node_id TEXT REFERENCES nodes(id) ON DELETE SET NULL
);
CREATE INDEX IF NOT EXISTS idx_enroll_tokens_expires
    ON enrollment_tokens(expires_at) WHERE consumed_at IS NULL;

CREATE TABLE IF NOT EXISTS node_tags (
    node_id TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    tag     TEXT NOT NULL,
    PRIMARY KEY (node_id, tag)
);
CREATE INDEX IF NOT EXISTS idx_node_tags_tag ON node_tags(tag);

CREATE TABLE IF NOT EXISTS audit_logs (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    actor_user_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    node_id       TEXT REFERENCES nodes(id) ON DELETE SET NULL,
    action        TEXT NOT NULL,
    target_path   TEXT,
    result        TEXT NOT NULL CHECK (result IN ('ok', 'denied', 'error')),
    summary       TEXT,
    created_at    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_audit_logs_node_time ON audit_logs(node_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_audit_logs_time ON audit_logs(created_at DESC);
