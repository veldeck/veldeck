use std::path::Path;
use std::str::FromStr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, SqlitePool};
use uuid::Uuid;
use veldeck_proto::v1::CapabilityMode;

use crate::crypto::{Vault, hash_password, random_token_hex, sha256_hex, verify_password};
use crate::error::CoreError;
use crate::models::{
    AuditLogEntry, CreateSshNodeInput, EnrollmentTokenCreated, Node, User, capability_mode_to_str,
};

#[derive(Clone)]
pub struct Database {
    pool: SqlitePool,
}

impl Database {
    pub async fn connect(db_path: &Path) -> Result<Self, CoreError> {
        if let Some(parent) = db_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }

        let db_url = format!("sqlite://{}", db_path.display());
        let opts = SqliteConnectOptions::from_str(&db_url)?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));

        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await?;

        sqlx::migrate!("./migrations").run(&pool).await?;

        Ok(Self { pool })
    }

    pub async fn connect_in_memory() -> Result<Self, CoreError> {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:")?
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await?;
        sqlx::migrate!("./migrations").run(&pool).await?;
        Ok(Self { pool })
    }

    /// Ensure an initial admin account exists if the `users` table is empty.
    pub async fn ensure_bootstrap_admin(
        &self,
        username: &str,
        password: &str,
    ) -> Result<bool, CoreError> {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&self.pool)
            .await?;
        if count > 0 {
            return Ok(false);
        }

        let id = Uuid::now_v7().to_string();
        let hash = hash_password(password)?;
        let now = now_unix_secs();
        sqlx::query(
            "INSERT INTO users (id, username, password_hash, role, created_at) VALUES (?, ?, ?, 'admin', ?)",
        )
        .bind(&id)
        .bind(username)
        .bind(&hash)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(true)
    }

    pub async fn authenticate_user(
        &self,
        username: &str,
        password: &str,
    ) -> Result<User, CoreError> {
        let row = sqlx::query(
            "SELECT id, username, password_hash, role, created_at FROM users WHERE username = ?",
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| CoreError::Unauthorized("invalid username or password".into()))?;

        let hash: String = row.get("password_hash");
        if !verify_password(password, &hash) {
            return Err(CoreError::Unauthorized(
                "invalid username or password".into(),
            ));
        }

        Ok(User {
            id: row.get("id"),
            username: row.get("username"),
            role: row.get("role"),
            created_at: row.get("created_at"),
        })
    }

    pub async fn create_session(
        &self,
        user_id: &str,
        ttl_secs: i64,
    ) -> Result<(String, i64), CoreError> {
        let raw_token = random_token_hex(32);
        let token_hash = sha256_hex(raw_token.as_bytes());
        let id = Uuid::now_v7().to_string();
        let now = now_unix_secs();
        let expires_at = now + ttl_secs;

        sqlx::query(
            "INSERT INTO sessions (id, user_id, token_hash, expires_at, created_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(user_id)
        .bind(&token_hash)
        .bind(expires_at)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok((raw_token, expires_at))
    }

    pub async fn get_user_by_session_token(&self, raw_token: &str) -> Result<User, CoreError> {
        let token_hash = sha256_hex(raw_token.as_bytes());
        let now = now_unix_secs();

        let row = sqlx::query(
            "SELECT u.id, u.username, u.role, u.created_at
             FROM sessions s
             JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = ? AND s.expires_at > ?",
        )
        .bind(&token_hash)
        .bind(now)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| CoreError::Unauthorized("invalid or expired session".into()))?;

        Ok(User {
            id: row.get("id"),
            username: row.get("username"),
            role: row.get("role"),
            created_at: row.get("created_at"),
        })
    }

    pub async fn revoke_session(&self, raw_token: &str) -> Result<(), CoreError> {
        let token_hash = sha256_hex(raw_token.as_bytes());
        sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
            .bind(&token_hash)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn create_enrollment_token(
        &self,
        created_by: &str,
        label: Option<String>,
        ttl_secs: i64,
        server_fingerprint: &str,
    ) -> Result<EnrollmentTokenCreated, CoreError> {
        let clamped_ttl = ttl_secs.clamp(60, 86_400);
        let id = Uuid::now_v7().to_string();
        let raw_token = format!("vdk_{}", random_token_hex(24));
        let token_hash = sha256_hex(raw_token.as_bytes());
        let expires_at = now_unix_secs() + clamped_ttl;

        sqlx::query(
            "INSERT INTO enrollment_tokens (id, token_hash, label, created_by, expires_at)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&token_hash)
        .bind(&label)
        .bind(created_by)
        .bind(expires_at)
        .execute(&self.pool)
        .await?;

        Ok(EnrollmentTokenCreated {
            id,
            token: raw_token,
            server_fingerprint: server_fingerprint.to_string(),
            expires_at,
        })
    }

    /// Atomically consume a valid single-use enrollment token and upsert the agent node.
    pub async fn consume_enrollment_and_register_agent(
        &self,
        raw_token: &str,
        agent_ed25519_pk: &str,
        capability_mode: CapabilityMode,
        hostname: &str,
        os_info: &str,
        agent_version: &str,
    ) -> Result<Node, CoreError> {
        let token_hash = sha256_hex(raw_token.as_bytes());
        let now = now_unix_secs();
        let cap_str = capability_mode_to_str(capability_mode);

        let mut tx = self.pool.begin().await?;

        let tok_row = sqlx::query(
            "SELECT id, label, expires_at, consumed_at
             FROM enrollment_tokens
             WHERE token_hash = ?",
        )
        .bind(&token_hash)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| CoreError::Unauthorized("invalid enrollment token".into()))?;

        let consumed_at: Option<i64> = tok_row.get("consumed_at");
        let expires_at: i64 = tok_row.get("expires_at");
        if consumed_at.is_some() {
            return Err(CoreError::Unauthorized(
                "enrollment token already consumed".into(),
            ));
        }
        if expires_at <= now {
            return Err(CoreError::Unauthorized("enrollment token expired".into()));
        }

        let token_id: String = tok_row.get("id");
        let label: Option<String> = tok_row.get("label");
        let node_name = label
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| hostname.to_string());

        let existing_node_id: Option<String> =
            sqlx::query_scalar("SELECT id FROM nodes WHERE agent_ed25519_pk = ?")
                .bind(agent_ed25519_pk)
                .fetch_optional(&mut *tx)
                .await?;

        let node_id = match existing_node_id {
            Some(id) => {
                sqlx::query(
                    "UPDATE nodes
                     SET name = ?, status = 'online', capability_mode = ?, os_info = ?,
                         agent_version = ?, last_seen_at = ?, updated_at = ?
                     WHERE id = ?",
                )
                .bind(&node_name)
                .bind(cap_str)
                .bind(os_info)
                .bind(agent_version)
                .bind(now)
                .bind(now)
                .bind(&id)
                .execute(&mut *tx)
                .await?;
                id
            }
            None => {
                let id = Uuid::now_v7().to_string();
                sqlx::query(
                    "INSERT INTO nodes (
                        id, name, transport_mode, status, capability_mode,
                        agent_ed25519_pk, os_info, agent_version, last_seen_at,
                        created_at, updated_at
                    ) VALUES (?, ?, 'agent', 'online', ?, ?, ?, ?, ?, ?, ?)",
                )
                .bind(&id)
                .bind(&node_name)
                .bind(cap_str)
                .bind(agent_ed25519_pk)
                .bind(os_info)
                .bind(agent_version)
                .bind(now)
                .bind(now)
                .bind(now)
                .execute(&mut *tx)
                .await?;
                id
            }
        };

        sqlx::query(
            "UPDATE enrollment_tokens
             SET consumed_at = ?, consumed_node_id = ?
             WHERE id = ?",
        )
        .bind(now)
        .bind(&node_id)
        .bind(&token_id)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        self.get_node(&node_id).await
    }

    pub async fn find_node_by_agent_pk(
        &self,
        agent_ed25519_pk: &str,
    ) -> Result<Option<Node>, CoreError> {
        let id: Option<String> =
            sqlx::query_scalar("SELECT id FROM nodes WHERE agent_ed25519_pk = ?")
                .bind(agent_ed25519_pk)
                .fetch_optional(&self.pool)
                .await?;
        match id {
            Some(id) => Ok(Some(self.get_node(&id).await?)),
            None => Ok(None),
        }
    }

    pub async fn mark_agent_online(
        &self,
        node_id: &str,
        capability_mode: CapabilityMode,
        agent_version: &str,
    ) -> Result<(), CoreError> {
        let now = now_unix_secs();
        sqlx::query(
            "UPDATE nodes
             SET status = 'online', capability_mode = ?, agent_version = ?, last_seen_at = ?, updated_at = ?
             WHERE id = ?",
        )
        .bind(capability_mode_to_str(capability_mode))
        .bind(agent_version)
        .bind(now)
        .bind(now)
        .bind(node_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn mark_node_status(&self, node_id: &str, status: &str) -> Result<(), CoreError> {
        let now = now_unix_secs();
        sqlx::query("UPDATE nodes SET status = ?, last_seen_at = ?, updated_at = ? WHERE id = ?")
            .bind(status)
            .bind(now)
            .bind(now)
            .bind(node_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn mark_all_agents_offline(&self) -> Result<(), CoreError> {
        sqlx::query("UPDATE nodes SET status = 'offline' WHERE transport_mode = 'agent'")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn create_ssh_node(
        &self,
        vault: &Vault,
        input: CreateSshNodeInput,
    ) -> Result<Node, CoreError> {
        if input.name.trim().is_empty()
            || input.ssh_host.trim().is_empty()
            || input.ssh_user.trim().is_empty()
            || input.secret.is_empty()
        {
            return Err(CoreError::Validation(
                "name, ssh_host, ssh_user, and secret are required".into(),
            ));
        }
        if !matches!(input.auth_type.as_str(), "private_key" | "password") {
            return Err(CoreError::Validation(
                "auth_type must be 'private_key' or 'password'".into(),
            ));
        }

        let (ciphertext, nonce) = vault.encrypt(input.secret.as_bytes())?;
        let id = Uuid::now_v7().to_string();
        let now = now_unix_secs();
        let port = i64::from(input.ssh_port.unwrap_or(22));

        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO nodes (
                id, name, transport_mode, status, capability_mode,
                ssh_host, ssh_port, ssh_user, ssh_host_key_fp, created_at, updated_at
            ) VALUES (?, ?, 'ssh', 'online', 'full', ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(input.name.trim())
        .bind(input.ssh_host.trim())
        .bind(port)
        .bind(input.ssh_user.trim())
        .bind(input.ssh_host_key_fp.as_deref())
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "INSERT INTO ssh_credentials (node_id, auth_type, encrypted_secret, nonce, updated_at)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&input.auth_type)
        .bind(&ciphertext)
        .bind(&nonce[..])
        .bind(now)
        .execute(&mut *tx)
        .await?;

        if let Some(tags) = input.tags {
            for tag in tags {
                let t = tag.trim();
                if !t.is_empty() {
                    sqlx::query("INSERT OR IGNORE INTO node_tags (node_id, tag) VALUES (?, ?)")
                        .bind(&id)
                        .bind(t)
                        .execute(&mut *tx)
                        .await?;
                }
            }
        }

        tx.commit().await?;
        self.get_node(&id).await
    }

    pub async fn get_ssh_secret(
        &self,
        vault: &Vault,
        node_id: &str,
    ) -> Result<(String, String), CoreError> {
        let row = sqlx::query(
            "SELECT auth_type, encrypted_secret, nonce FROM ssh_credentials WHERE node_id = ?",
        )
        .bind(node_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| CoreError::NotFound("SSH credentials not found".into()))?;

        let auth_type: String = row.get("auth_type");
        let ciphertext: Vec<u8> = row.get("encrypted_secret");
        let nonce: Vec<u8> = row.get("nonce");
        let plain = vault.decrypt(&ciphertext, &nonce)?;
        let secret = String::from_utf8(plain)
            .map_err(|_| CoreError::Crypto("decrypted SSH credential is not valid UTF-8".into()))?;
        Ok((auth_type, secret))
    }

    pub async fn update_ssh_host_key_fp(
        &self,
        node_id: &str,
        fingerprint: &str,
    ) -> Result<(), CoreError> {
        let now = now_unix_secs();
        sqlx::query("UPDATE nodes SET ssh_host_key_fp = ?, updated_at = ? WHERE id = ?")
            .bind(fingerprint)
            .bind(now)
            .bind(node_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn get_node(&self, node_id: &str) -> Result<Node, CoreError> {
        let row = sqlx::query(
            "SELECT id, name, transport_mode, status, capability_mode, agent_ed25519_pk,
                    ssh_host, ssh_port, ssh_user, ssh_host_key_fp, os_info, agent_version,
                    last_seen_at, created_at, updated_at
             FROM nodes WHERE id = ?",
        )
        .bind(node_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| CoreError::NotFound(format!("node {node_id} not found")))?;

        let tags: Vec<String> =
            sqlx::query_scalar("SELECT tag FROM node_tags WHERE node_id = ? ORDER BY tag")
                .bind(node_id)
                .fetch_all(&self.pool)
                .await?;

        Ok(Node {
            id: row.get("id"),
            name: row.get("name"),
            transport_mode: row.get("transport_mode"),
            status: row.get("status"),
            capability_mode: row.get("capability_mode"),
            agent_ed25519_pk: row.get("agent_ed25519_pk"),
            ssh_host: row.get("ssh_host"),
            ssh_port: row.get("ssh_port"),
            ssh_user: row.get("ssh_user"),
            ssh_host_key_fp: row.get("ssh_host_key_fp"),
            os_info: row.get("os_info"),
            agent_version: row.get("agent_version"),
            last_seen_at: row.get("last_seen_at"),
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
            tags,
        })
    }

    pub async fn list_nodes(
        &self,
        status_filter: Option<&str>,
        limit: i64,
    ) -> Result<Vec<Node>, CoreError> {
        let bounded_limit = limit.clamp(1, 100);
        let ids: Vec<String> = match status_filter {
            Some(st) => {
                sqlx::query_scalar(
                    "SELECT id FROM nodes WHERE status = ? ORDER BY created_at DESC LIMIT ?",
                )
                .bind(st)
                .bind(bounded_limit)
                .fetch_all(&self.pool)
                .await?
            }
            None => {
                sqlx::query_scalar("SELECT id FROM nodes ORDER BY created_at DESC LIMIT ?")
                    .bind(bounded_limit)
                    .fetch_all(&self.pool)
                    .await?
            }
        };

        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            out.push(self.get_node(&id).await?);
        }
        Ok(out)
    }

    pub async fn delete_node(&self, node_id: &str) -> Result<(), CoreError> {
        let res = sqlx::query("DELETE FROM nodes WHERE id = ?")
            .bind(node_id)
            .execute(&self.pool)
            .await?;
        if res.rows_affected() == 0 {
            return Err(CoreError::NotFound(format!("node {node_id} not found")));
        }
        Ok(())
    }

    pub async fn record_audit(
        &self,
        actor_user_id: Option<&str>,
        node_id: Option<&str>,
        action: &str,
        target_path: Option<&str>,
        result: &str,
        summary: Option<&str>,
    ) -> Result<(), CoreError> {
        let now = now_unix_secs();
        sqlx::query(
            "INSERT INTO audit_logs (actor_user_id, node_id, action, target_path, result, summary, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(actor_user_id)
        .bind(node_id)
        .bind(action)
        .bind(target_path)
        .bind(result)
        .bind(summary)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_audit_logs(
        &self,
        node_id: Option<&str>,
        limit: i64,
    ) -> Result<Vec<AuditLogEntry>, CoreError> {
        let bounded = limit.clamp(1, 200);
        let rows = match node_id {
            Some(nid) => {
                sqlx::query(
                    "SELECT id, actor_user_id, node_id, action, target_path, result, summary, created_at
                     FROM audit_logs WHERE node_id = ? ORDER BY id DESC LIMIT ?",
                )
                .bind(nid)
                .bind(bounded)
                .fetch_all(&self.pool)
                .await?
            }
            None => {
                sqlx::query(
                    "SELECT id, actor_user_id, node_id, action, target_path, result, summary, created_at
                     FROM audit_logs ORDER BY id DESC LIMIT ?",
                )
                .bind(bounded)
                .fetch_all(&self.pool)
                .await?
            }
        };

        Ok(rows
            .into_iter()
            .map(|r| AuditLogEntry {
                id: r.get("id"),
                actor_user_id: r.get("actor_user_id"),
                node_id: r.get("node_id"),
                action: r.get("action"),
                target_path: r.get("target_path"),
                result: r.get("result"),
                summary: r.get("summary"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    /// Perform an online consistent SQLite WAL snapshot using `VACUUM INTO`.
    /// Never includes `master.key` (operators must back up the master key separately).
    pub async fn create_online_backup(&self, dest_path: &Path) -> Result<u64, CoreError> {
        if let Some(parent) = dest_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        if dest_path.exists() {
            std::fs::remove_file(dest_path)?;
        }
        let escaped = dest_path.display().to_string().replace('\'', "''");
        let sql = format!("VACUUM INTO '{escaped}'");
        sqlx::query(&sql).execute(&self.pool).await?;
        let meta = std::fs::metadata(dest_path)?;
        Ok(meta.len())
    }
}

pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
