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
    AuditLogEntry, ClamAvThreatDto, CreateSshNodeInput, EnrollmentTokenCreated,
    MetricsHistoryPointDto, Node, SecurityScanRunDto, UpdateSshNodeInput, User,
    capability_mode_to_str,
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

        let now = now_unix_secs();
        let _ = sqlx::query(
            "UPDATE async_tasks SET status = 'error', error = 'interrupted on restart', finished_at = ? WHERE status = 'running'",
        )
        .bind(now)
        .execute(&pool)
        .await;
        let _ = sqlx::query(
            "UPDATE security_scan_runs SET status = 'error', summary = 'interrupted on restart', finished_at = ? WHERE status = 'running'",
        )
        .bind(now)
        .execute(&pool)
        .await;

        Ok(Self { pool })
    }

    pub(crate) fn pool(&self) -> &SqlitePool {
        &self.pool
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

    /// Ensure the built-in local desktop operator row exists so audit logs and
    /// enrollment tokens created under Tauri Local Mode satisfy FK constraints.
    pub async fn ensure_local_desktop_user(&self) -> Result<(), CoreError> {
        let now = now_unix_secs();
        sqlx::query(
            "INSERT OR IGNORE INTO users (id, username, password_hash, role, created_at) VALUES ('local-desktop', 'local', '!', 'admin', ?)",
        )
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn has_real_admin(&self) -> Result<bool, CoreError> {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM users WHERE role = 'admin' AND id != 'local-desktop'",
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(count > 0)
    }

    pub async fn create_initial_admin(
        &self,
        username: &str,
        password: &str,
    ) -> Result<User, CoreError> {
        let username = username.trim();
        if !(3..=64).contains(&username.len()) {
            return Err(CoreError::Validation(
                "username must be 3..=64 characters".into(),
            ));
        }
        if password.len() < 8 {
            return Err(CoreError::Validation(
                "password must be at least 8 characters".into(),
            ));
        }
        if self.has_real_admin().await? {
            return Err(CoreError::Conflict(
                "control plane is already initialized".into(),
            ));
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

        Ok(User {
            id,
            username: username.to_string(),
            role: "admin".to_string(),
            created_at: now,
        })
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

    /// Check whether an enrollment token exists, has not expired, and has not been consumed yet
    /// (without consuming it). Used to gate `/agent/v1/install.sh` and `/agent/v1/binary/*`.
    pub async fn verify_enrollment_token_active(&self, raw_token: &str) -> Result<bool, CoreError> {
        let trimmed = raw_token.trim();
        if trimmed.is_empty() {
            return Ok(false);
        }
        let token_hash = sha256_hex(trimmed.as_bytes());
        let now = now_unix_secs();
        let row = sqlx::query(
            "SELECT expires_at, consumed_at FROM enrollment_tokens WHERE token_hash = ?",
        )
        .bind(&token_hash)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(false);
        };
        let expires_at: i64 = row.get("expires_at");
        let consumed_at: Option<i64> = row.get("consumed_at");
        Ok(consumed_at.is_none() && expires_at > now)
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

    pub async fn update_ssh_node(
        &self,
        vault: &Vault,
        node_id: &str,
        input: UpdateSshNodeInput,
    ) -> Result<Node, CoreError> {
        let existing = self.get_node(node_id).await?;
        if existing.transport_mode != "ssh" {
            return Err(CoreError::Validation(
                "only SSH nodes can be edited via this endpoint".into(),
            ));
        }
        if input.name.trim().is_empty()
            || input.ssh_host.trim().is_empty()
            || input.ssh_user.trim().is_empty()
        {
            return Err(CoreError::Validation(
                "name, ssh_host, and ssh_user are required".into(),
            ));
        }

        let now = now_unix_secs();
        let port = i64::from(
            input
                .ssh_port
                .unwrap_or_else(|| existing.ssh_port.unwrap_or(22) as u16),
        );
        let reset_fp = input.reset_host_key_fp.unwrap_or(false);

        let mut tx = self.pool.begin().await?;
        if reset_fp {
            sqlx::query(
                "UPDATE nodes
                 SET name = ?, ssh_host = ?, ssh_port = ?, ssh_user = ?, ssh_host_key_fp = NULL, updated_at = ?
                 WHERE id = ?",
            )
            .bind(input.name.trim())
            .bind(input.ssh_host.trim())
            .bind(port)
            .bind(input.ssh_user.trim())
            .bind(now)
            .bind(node_id)
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query(
                "UPDATE nodes
                 SET name = ?, ssh_host = ?, ssh_port = ?, ssh_user = ?, updated_at = ?
                 WHERE id = ?",
            )
            .bind(input.name.trim())
            .bind(input.ssh_host.trim())
            .bind(port)
            .bind(input.ssh_user.trim())
            .bind(now)
            .bind(node_id)
            .execute(&mut *tx)
            .await?;
        }

        if let Some(secret) = input.secret.as_deref()
            && !secret.is_empty()
        {
            let auth_type = input.auth_type.as_deref().unwrap_or("private_key");
            if !matches!(auth_type, "private_key" | "password") {
                return Err(CoreError::Validation(
                    "auth_type must be 'private_key' or 'password'".into(),
                ));
            }
            let (ciphertext, nonce) = vault.encrypt(secret.as_bytes())?;
            sqlx::query(
                "UPDATE ssh_credentials
                 SET auth_type = ?, encrypted_secret = ?, nonce = ?, updated_at = ?
                 WHERE node_id = ?",
            )
            .bind(auth_type)
            .bind(&ciphertext)
            .bind(&nonce[..])
            .bind(now)
            .bind(node_id)
            .execute(&mut *tx)
            .await?;
        }

        if let Some(tags) = input.tags {
            sqlx::query("DELETE FROM node_tags WHERE node_id = ?")
                .bind(node_id)
                .execute(&mut *tx)
                .await?;
            for tag in tags {
                let t = tag.trim();
                if !t.is_empty() {
                    sqlx::query("INSERT OR IGNORE INTO node_tags (node_id, tag) VALUES (?, ?)")
                        .bind(node_id)
                        .bind(t)
                        .execute(&mut *tx)
                        .await?;
                }
            }
        }

        tx.commit().await?;
        self.get_node(node_id).await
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

    /// Clear short-lived auth artifacts (`sessions`, `enrollment_tokens`) and
    /// checkpoint WAL before uninstall while keeping users, nodes, encrypted SSH
    /// credentials, tags, and audit logs intact for reinstall recovery.
    pub async fn sanitize_ephemeral_auth_for_uninstall(&self) -> Result<(), CoreError> {
        sqlx::query("DELETE FROM sessions").execute(&self.pool).await?;
        sqlx::query("DELETE FROM enrollment_tokens")
            .execute(&self.pool)
            .await?;
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn insert_metrics_history(
        &self,
        node_id: &str,
        pt: &MetricsHistoryPointDto,
    ) -> Result<(), CoreError> {
        sqlx::query(
            "INSERT INTO node_metrics_history (
                node_id, ts_ms, cpu_pct, cpu_iowait_pct, mem_pct, mem_used_bytes, mem_total_bytes,
                load_1m, net_rx_bps, net_tx_bps, disk_read_bps, disk_write_bps, tcp_established
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(node_id)
        .bind(pt.ts_ms)
        .bind(f64::from(pt.cpu_pct))
        .bind(f64::from(pt.cpu_iowait_pct))
        .bind(f64::from(pt.mem_pct))
        .bind(pt.mem_used_bytes as i64)
        .bind(pt.mem_total_bytes as i64)
        .bind(pt.load_1m)
        .bind(pt.net_rx_bps)
        .bind(pt.net_tx_bps)
        .bind(pt.disk_read_bps)
        .bind(pt.disk_write_bps)
        .bind(i64::from(pt.tcp_established))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn prune_metrics_history_older_than(&self, cutoff_ms: i64) -> Result<(), CoreError> {
        sqlx::query("DELETE FROM node_metrics_history WHERE ts_ms < ?")
            .bind(cutoff_ms)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn query_metrics_history(
        &self,
        node_id: &str,
        since_ms: i64,
        max_points: usize,
    ) -> Result<Vec<MetricsHistoryPointDto>, CoreError> {
        let rows = sqlx::query(
            "SELECT ts_ms, cpu_pct, cpu_iowait_pct, mem_pct, mem_used_bytes, mem_total_bytes,
                    load_1m, net_rx_bps, net_tx_bps, disk_read_bps, disk_write_bps, tcp_established
             FROM node_metrics_history
             WHERE node_id = ? AND ts_ms >= ?
             ORDER BY ts_ms ASC",
        )
        .bind(node_id)
        .bind(since_ms)
        .fetch_all(&self.pool)
        .await?;

        let raw: Vec<MetricsHistoryPointDto> = rows
            .into_iter()
            .map(|r| MetricsHistoryPointDto {
                ts_ms: r.get("ts_ms"),
                cpu_pct: r.get::<f64, _>("cpu_pct") as f32,
                cpu_iowait_pct: r.get::<f64, _>("cpu_iowait_pct") as f32,
                mem_pct: r.get::<f64, _>("mem_pct") as f32,
                mem_used_bytes: r.get::<i64, _>("mem_used_bytes").max(0) as u64,
                mem_total_bytes: r.get::<i64, _>("mem_total_bytes").max(0) as u64,
                load_1m: r.get("load_1m"),
                net_rx_bps: r.get("net_rx_bps"),
                net_tx_bps: r.get("net_tx_bps"),
                disk_read_bps: r.get("disk_read_bps"),
                disk_write_bps: r.get("disk_write_bps"),
                tcp_established: r.get::<i64, _>("tcp_established").max(0) as u32,
            })
            .collect();

        let cap = max_points.max(1);
        if raw.len() <= cap {
            return Ok(raw);
        }

        let mut downsampled = Vec::with_capacity(cap);
        let n = raw.len();
        for bucket_idx in 0..cap {
            let start = (bucket_idx * n) / cap;
            let end = (((bucket_idx + 1) * n) / cap).max(start + 1).min(n);
            let slice = &raw[start..end];
            let count = slice.len() as f64;
            let last = &slice[slice.len() - 1];

            let mut cpu_sum = 0.0f64;
            let mut iowait_sum = 0.0f64;
            let mut mem_pct_sum = 0.0f64;
            let mut mem_used_sum = 0u128;
            let mut load_sum = 0.0f64;
            let mut rx_sum = 0.0f64;
            let mut tx_sum = 0.0f64;
            let mut dr_sum = 0.0f64;
            let mut dw_sum = 0.0f64;
            let mut tcp_sum = 0u64;

            for item in slice {
                cpu_sum += f64::from(item.cpu_pct);
                iowait_sum += f64::from(item.cpu_iowait_pct);
                mem_pct_sum += f64::from(item.mem_pct);
                mem_used_sum += u128::from(item.mem_used_bytes);
                load_sum += item.load_1m;
                rx_sum += item.net_rx_bps;
                tx_sum += item.net_tx_bps;
                dr_sum += item.disk_read_bps;
                dw_sum += item.disk_write_bps;
                tcp_sum += u64::from(item.tcp_established);
            }

            downsampled.push(MetricsHistoryPointDto {
                ts_ms: last.ts_ms,
                cpu_pct: (cpu_sum / count) as f32,
                cpu_iowait_pct: (iowait_sum / count) as f32,
                mem_pct: (mem_pct_sum / count) as f32,
                mem_used_bytes: (mem_used_sum / (slice.len() as u128)) as u64,
                mem_total_bytes: last.mem_total_bytes,
                load_1m: load_sum / count,
                net_rx_bps: rx_sum / count,
                net_tx_bps: tx_sum / count,
                disk_read_bps: dr_sum / count,
                disk_write_bps: dw_sum / count,
                tcp_established: (tcp_sum as f64 / count).round() as u32,
            });
        }
        Ok(downsampled)
    }

    pub async fn create_security_scan(
        &self,
        node_id: &str,
        task_id: Option<&str>,
        engine: &str,
        target_path: &str,
    ) -> Result<SecurityScanRunDto, CoreError> {
        let id = Uuid::now_v7().to_string();
        let now = now_unix_secs();
        sqlx::query(
            "INSERT INTO security_scan_runs (
                id, node_id, task_id, engine, target_path, status, scanned_files, infected_count, threats_json, started_at
            ) VALUES (?, ?, ?, ?, ?, 'running', 0, 0, '[]', ?)",
        )
        .bind(&id)
        .bind(node_id)
        .bind(task_id)
        .bind(engine)
        .bind(target_path)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(SecurityScanRunDto {
            id,
            node_id: node_id.to_string(),
            task_id: task_id.map(ToString::to_string),
            engine: engine.to_string(),
            target_path: target_path.to_string(),
            status: "running".to_string(),
            scanned_files: 0,
            infected_count: 0,
            threats: Vec::new(),
            summary: None,
            started_at: now,
            finished_at: None,
        })
    }

    pub async fn finish_security_scan(
        &self,
        scan_id: &str,
        status: &str,
        scanned_files: u64,
        infected_count: u64,
        threats: &[ClamAvThreatDto],
        summary: Option<&str>,
    ) -> Result<(), CoreError> {
        let now = now_unix_secs();
        let threats_json = serde_json::to_string(threats).unwrap_or_else(|_| "[]".into());
        sqlx::query(
            "UPDATE security_scan_runs
             SET status = ?, scanned_files = ?, infected_count = ?, threats_json = ?, summary = ?, finished_at = ?
             WHERE id = ?",
        )
        .bind(status)
        .bind(scanned_files as i64)
        .bind(infected_count as i64)
        .bind(&threats_json)
        .bind(summary)
        .bind(now)
        .bind(scan_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_security_scans(
        &self,
        node_id: &str,
        limit: i64,
    ) -> Result<Vec<SecurityScanRunDto>, CoreError> {
        let rows = sqlx::query(
            "SELECT id, node_id, task_id, engine, target_path, status, scanned_files, infected_count,
                    threats_json, summary, started_at, finished_at
             FROM security_scan_runs
             WHERE node_id = ?
             ORDER BY started_at DESC
             LIMIT ?",
        )
        .bind(node_id)
        .bind(limit.clamp(1, 100))
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| {
                let threats_raw: String = r.get("threats_json");
                let threats: Vec<ClamAvThreatDto> =
                    serde_json::from_str(&threats_raw).unwrap_or_default();
                SecurityScanRunDto {
                    id: r.get("id"),
                    node_id: r.get("node_id"),
                    task_id: r.get("task_id"),
                    engine: r.get("engine"),
                    target_path: r.get("target_path"),
                    status: r.get("status"),
                    scanned_files: r.get::<i64, _>("scanned_files").max(0) as u64,
                    infected_count: r.get::<i64, _>("infected_count").max(0) as u64,
                    threats,
                    summary: r.get("summary"),
                    started_at: r.get("started_at"),
                    finished_at: r.get("finished_at"),
                }
            })
            .collect())
    }

    pub async fn get_setting(&self, key: &str) -> Result<Option<String>, CoreError> {
        let val: Option<String> =
            sqlx::query_scalar("SELECT value FROM panel_settings WHERE key = ?")
                .bind(key)
                .fetch_optional(&self.pool)
                .await?;
        Ok(val)
    }

    pub async fn set_setting(&self, key: &str, value: &str) -> Result<(), CoreError> {
        let now = now_unix_secs();
        sqlx::query(
            "INSERT INTO panel_settings (key, value, updated_at)
             VALUES (?, ?, ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        )
        .bind(key)
        .bind(value)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_setting(&self, key: &str) -> Result<(), CoreError> {
        sqlx::query("DELETE FROM panel_settings WHERE key = ?")
            .bind(key)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn uninstall_keep_sanitizes_ephemeral_auth_and_preserves_core_data() {
        let dir = std::env::temp_dir().join(format!(
            "veldeck-db-uninstall-test-{}-{}",
            std::process::id(),
            crate::crypto::random_token_hex(4)
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let db = Database::connect(&dir.join("veldeck.db")).await.unwrap();
        let vault = Vault::load_or_create(&dir.join("master.key")).unwrap();

        let admin = db
            .create_initial_admin("admin", "StrongPass123!")
            .await
            .unwrap();
        let (session_tok, _) = db.create_session(&admin.id, 3600).await.unwrap();
        let _enroll = db
            .create_enrollment_token(&admin.id, Some("edge-1".to_string()), 900, "test-server-fp")
            .await
            .unwrap();
        let node = db
            .create_ssh_node(
                &vault,
                CreateSshNodeInput {
                    name: "prod-ssh".into(),
                    ssh_host: "10.0.0.10".into(),
                    ssh_port: Some(22),
                    ssh_user: "ops".into(),
                    auth_type: "password".into(),
                    secret: "ssh-secret-pw".into(),
                    ssh_host_key_fp: None,
                    tags: None,
                },
            )
            .await
            .unwrap();

        db.sanitize_ephemeral_auth_for_uninstall().await.unwrap();

        assert!(db.get_user_by_session_token(&session_tok).await.is_err());
        let enroll_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM enrollment_tokens")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(enroll_count, 0);

        assert!(db.has_real_admin().await.unwrap());
        let nodes = db.list_nodes(None, 10).await.unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].id, node.id);

        let reloaded_vault = Vault::load_or_create(&dir.join("master.key")).unwrap();
        let (auth_type, secret) = db.get_ssh_secret(&reloaded_vault, &node.id).await.unwrap();
        assert_eq!(auth_type, "password");
        assert_eq!(secret, "ssh-secret-pw");

        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn update_ssh_node_preserves_secret_and_updates_tags_and_fp() {
        let dir = std::env::temp_dir().join(format!(
            "veldeck-db-update-ssh-{}-{}",
            std::process::id(),
            crate::crypto::random_token_hex(4)
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let db = Database::connect(&dir.join("veldeck.db")).await.unwrap();
        let vault = Vault::load_or_create(&dir.join("master.key")).unwrap();

        let created = db
            .create_ssh_node(
                &vault,
                CreateSshNodeInput {
                    name: "initial".into(),
                    ssh_host: "10.0.0.1".into(),
                    ssh_port: Some(22),
                    ssh_user: "root".into(),
                    auth_type: "password".into(),
                    secret: "keep-me-secret".into(),
                    ssh_host_key_fp: Some("SHA256:abc".into()),
                    tags: Some(vec!["dev".into()]),
                },
            )
            .await
            .unwrap();

        let updated = db
            .update_ssh_node(
                &vault,
                &created.id,
                UpdateSshNodeInput {
                    name: "prod-web".into(),
                    ssh_host: "10.0.0.2".into(),
                    ssh_port: Some(2222),
                    ssh_user: "ops".into(),
                    auth_type: None,
                    secret: None,
                    tags: Some(vec!["prod".into(), "web".into()]),
                    reset_host_key_fp: Some(true),
                },
            )
            .await
            .unwrap();

        assert_eq!(updated.name, "prod-web");
        assert_eq!(updated.ssh_host.as_deref(), Some("10.0.0.2"));
        assert_eq!(updated.ssh_port, Some(2222));
        assert_eq!(updated.ssh_user.as_deref(), Some("ops"));
        assert!(updated.ssh_host_key_fp.is_none());
        assert_eq!(updated.tags, vec!["prod".to_string(), "web".to_string()]);

        let (auth_type, secret) = db.get_ssh_secret(&vault, &created.id).await.unwrap();
        assert_eq!(auth_type, "password");
        assert_eq!(secret, "keep-me-secret");

        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn metrics_history_inserts_downsamples_and_prunes() {
        let db = Database::connect_in_memory().await.unwrap();
        let vault = Vault::new([7u8; 32]);
        let node = db
            .create_ssh_node(
                &vault,
                CreateSshNodeInput {
                    name: "hist-node".into(),
                    ssh_host: "10.0.0.5".into(),
                    ssh_port: Some(22),
                    ssh_user: "root".into(),
                    auth_type: "password".into(),
                    secret: "pw".into(),
                    ssh_host_key_fp: None,
                    tags: None,
                },
            )
            .await
            .unwrap();

        for i in 0..10i64 {
            db.insert_metrics_history(
                &node.id,
                &MetricsHistoryPointDto {
                    ts_ms: 1_000 + i * 15_000,
                    cpu_pct: (i * 5) as f32,
                    cpu_iowait_pct: 1.0,
                    mem_pct: 40.0 + i as f32,
                    mem_used_bytes: 1_000_000 + (i as u64) * 1000,
                    mem_total_bytes: 8_000_000,
                    load_1m: 0.5,
                    net_rx_bps: 100.0 * i as f64,
                    net_tx_bps: 50.0 * i as f64,
                    disk_read_bps: 200.0,
                    disk_write_bps: 100.0,
                    tcp_established: 12,
                },
            )
            .await
            .unwrap();
        }

        let all = db.query_metrics_history(&node.id, 0, 50).await.unwrap();
        assert_eq!(all.len(), 10);

        let downsampled = db.query_metrics_history(&node.id, 0, 4).await.unwrap();
        assert_eq!(downsampled.len(), 4);
        assert_eq!(downsampled[3].ts_ms, 1_000 + 9 * 15_000);

        db.prune_metrics_history_older_than(1_000 + 5 * 15_000)
            .await
            .unwrap();
        let remaining = db.query_metrics_history(&node.id, 0, 50).await.unwrap();
        assert_eq!(remaining.len(), 5);
    }

    #[tokio::test]
    async fn security_scan_lifecycle_persists_threats_and_lists_latest() {
        let db = Database::connect_in_memory().await.unwrap();
        let vault = Vault::new([9u8; 32]);
        let node = db
            .create_ssh_node(
                &vault,
                CreateSshNodeInput {
                    name: "sec-node".into(),
                    ssh_host: "10.0.0.8".into(),
                    ssh_port: Some(22),
                    ssh_user: "root".into(),
                    auth_type: "password".into(),
                    secret: "pw".into(),
                    ssh_host_key_fp: None,
                    tags: None,
                },
            )
            .await
            .unwrap();

        let created = db
            .create_security_scan(&node.id, Some("task-1"), "clamav", "/var/www")
            .await
            .unwrap();
        assert_eq!(created.status, "running");

        let threats = vec![ClamAvThreatDto {
            file_path: "/var/www/shell.php".into(),
            signature: "Php.Webshell.Generic".into(),
        }];
        db.finish_security_scan(
            &created.id,
            "infected",
            320,
            1,
            &threats,
            Some("1 threat found"),
        )
        .await
        .unwrap();

        let runs = db.list_security_scans(&node.id, 10).await.unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, "infected");
        assert_eq!(runs[0].scanned_files, 320);
        assert_eq!(runs[0].infected_count, 1);
        assert_eq!(runs[0].threats.len(), 1);
        assert_eq!(runs[0].threats[0].signature, "Php.Webshell.Generic");
    }

    #[tokio::test]
    async fn verify_enrollment_token_active_tracks_validity_and_consumption() {
        let db = Database::connect_in_memory().await.unwrap();
        db.ensure_local_desktop_user().await.unwrap();
        let created = db
            .create_enrollment_token("local-desktop", Some("edge-a".into()), 900, "fp-1")
            .await
            .unwrap();

        assert!(db.verify_enrollment_token_active(&created.token).await.unwrap());
        assert!(!db.verify_enrollment_token_active("vdk_invalid").await.unwrap());
        assert!(!db.verify_enrollment_token_active("").await.unwrap());

        db.consume_enrollment_and_register_agent(
            &created.token,
            "agent-pk-hex-12345678",
            CapabilityMode::Full,
            "edge-a",
            "Ubuntu 24.04",
            "0.1.0",
        )
        .await
        .unwrap();

        assert!(!db.verify_enrollment_token_active(&created.token).await.unwrap());
    }

    #[tokio::test]
    async fn panel_settings_kv_roundtrips_and_deletes() {
        let db = Database::connect_in_memory().await.unwrap();
        assert_eq!(db.get_setting("panel.public_url").await.unwrap(), None);

        db.set_setting("panel.public_url", "http://192.168.1.10:8080")
            .await
            .unwrap();
        assert_eq!(
            db.get_setting("panel.public_url").await.unwrap().as_deref(),
            Some("http://192.168.1.10:8080")
        );

        db.set_setting("panel.public_url", "https://deck.example.com")
            .await
            .unwrap();
        assert_eq!(
            db.get_setting("panel.public_url").await.unwrap().as_deref(),
            Some("https://deck.example.com")
        );

        db.delete_setting("panel.public_url").await.unwrap();
        assert_eq!(db.get_setting("panel.public_url").await.unwrap(), None);
    }
}
