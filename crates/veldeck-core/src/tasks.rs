use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sqlx::Row;
use tokio::sync::{RwLock, broadcast};
use uuid::Uuid;

use crate::db::Database;
use crate::error::CoreError;
use crate::models::AsyncTaskDto;

const MAX_STORED_LOG_BYTES: usize = 256 * 1024;
const CHANNEL_CAPACITY: usize = 256;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TaskStreamEvent {
    Snapshot {
        task: AsyncTaskDto,
    },
    Log {
        task_id: String,
        chunk: String,
    },
    Done {
        task_id: String,
        status: String,
        summary: Option<String>,
        error: Option<String>,
        finished_at: i64,
    },
}

#[derive(Clone)]
pub struct TaskManager {
    db: Database,
    channels: Arc<RwLock<HashMap<String, broadcast::Sender<TaskStreamEvent>>>>,
}

impl TaskManager {
    pub fn new(db: Database) -> Self {
        Self {
            db,
            channels: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn create_task(
        &self,
        node_id: Option<&str>,
        actor_id: Option<&str>,
        category: &str,
        title: &str,
        target: Option<&str>,
    ) -> Result<AsyncTaskDto, CoreError> {
        let id = Uuid::now_v7().to_string();
        let now = now_unix_secs();

        sqlx::query(
            "INSERT INTO async_tasks (id, node_id, actor_id, category, title, target, status, log_text, created_at)
             VALUES (?, ?, ?, ?, ?, ?, 'running', '', ?)",
        )
        .bind(&id)
        .bind(node_id)
        .bind(actor_id)
        .bind(category)
        .bind(title)
        .bind(target)
        .bind(now)
        .execute(self.db.pool())
        .await?;

        let (tx, _rx) = broadcast::channel(CHANNEL_CAPACITY);
        self.channels.write().await.insert(id.clone(), tx);

        Ok(AsyncTaskDto {
            id,
            node_id: node_id.map(ToString::to_string),
            actor_id: actor_id.map(ToString::to_string),
            category: category.to_string(),
            title: title.to_string(),
            target: target.map(ToString::to_string),
            status: "running".to_string(),
            summary: None,
            log_text: String::new(),
            error: None,
            created_at: now,
            finished_at: None,
        })
    }

    pub async fn append_log(&self, task_id: &str, chunk: &str) -> Result<(), CoreError> {
        if chunk.is_empty() {
            return Ok(());
        }

        let existing: Option<String> =
            sqlx::query_scalar("SELECT log_text FROM async_tasks WHERE id = ?")
                .bind(task_id)
                .fetch_optional(self.db.pool())
                .await?;

        if let Some(mut buf) = existing {
            buf.push_str(chunk);
            if buf.len() > MAX_STORED_LOG_BYTES {
                let mut start = buf.len() - MAX_STORED_LOG_BYTES;
                while !buf.is_char_boundary(start) {
                    start += 1;
                }
                buf = format!("...[truncated]...\n{}", &buf[start..]);
            }
            sqlx::query("UPDATE async_tasks SET log_text = ? WHERE id = ?")
                .bind(&buf)
                .bind(task_id)
                .execute(self.db.pool())
                .await?;
        }

        if let Some(tx) = self.channels.read().await.get(task_id).cloned() {
            let _ = tx.send(TaskStreamEvent::Log {
                task_id: task_id.to_string(),
                chunk: chunk.to_string(),
            });
        }

        Ok(())
    }

    pub async fn finish_ok(
        &self,
        task_id: &str,
        summary: Option<&str>,
    ) -> Result<(), CoreError> {
        let now = now_unix_secs();
        sqlx::query(
            "UPDATE async_tasks SET status = 'success', summary = ?, finished_at = ? WHERE id = ?",
        )
        .bind(summary)
        .bind(now)
        .bind(task_id)
        .execute(self.db.pool())
        .await?;

        if let Some(tx) = self.channels.write().await.remove(task_id) {
            let _ = tx.send(TaskStreamEvent::Done {
                task_id: task_id.to_string(),
                status: "success".to_string(),
                summary: summary.map(ToString::to_string),
                error: None,
                finished_at: now,
            });
        }
        Ok(())
    }

    pub async fn finish_err(&self, task_id: &str, error: &str) -> Result<(), CoreError> {
        let now = now_unix_secs();
        sqlx::query(
            "UPDATE async_tasks SET status = 'error', error = ?, finished_at = ? WHERE id = ?",
        )
        .bind(error)
        .bind(now)
        .bind(task_id)
        .execute(self.db.pool())
        .await?;

        if let Some(tx) = self.channels.write().await.remove(task_id) {
            let _ = tx.send(TaskStreamEvent::Done {
                task_id: task_id.to_string(),
                status: "error".to_string(),
                summary: None,
                error: Some(error.to_string()),
                finished_at: now,
            });
        }
        Ok(())
    }

    pub async fn get_task(&self, task_id: &str) -> Result<AsyncTaskDto, CoreError> {
        let row = sqlx::query(
            "SELECT id, node_id, actor_id, category, title, target, status, summary, log_text, error, created_at, finished_at
             FROM async_tasks WHERE id = ?",
        )
        .bind(task_id)
        .fetch_optional(self.db.pool())
        .await?
        .ok_or_else(|| CoreError::NotFound(format!("task '{task_id}' not found")))?;

        Ok(row_to_dto(&row))
    }

    pub async fn list_tasks(
        &self,
        node_id: Option<&str>,
        limit: i64,
    ) -> Result<Vec<AsyncTaskDto>, CoreError> {
        let limit = limit.clamp(1, 200);
        let rows = if let Some(nid) = node_id {
            sqlx::query(
                "SELECT id, node_id, actor_id, category, title, target, status, summary, log_text, error, created_at, finished_at
                 FROM async_tasks WHERE node_id = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
            )
            .bind(nid)
            .bind(limit)
            .fetch_all(self.db.pool())
            .await?
        } else {
            sqlx::query(
                "SELECT id, node_id, actor_id, category, title, target, status, summary, log_text, error, created_at, finished_at
                 FROM async_tasks ORDER BY created_at DESC, rowid DESC LIMIT ?",
            )
            .bind(limit)
            .fetch_all(self.db.pool())
            .await?
        };

        Ok(rows.iter().map(row_to_dto).collect())
    }

    pub async fn subscribe(
        &self,
        task_id: &str,
    ) -> Result<(AsyncTaskDto, Option<broadcast::Receiver<TaskStreamEvent>>), CoreError> {
        let task = self.get_task(task_id).await?;
        let rx = if task.status == "running" {
            self.channels
                .read()
                .await
                .get(task_id)
                .map(|tx| tx.subscribe())
        } else {
            None
        };
        Ok((task, rx))
    }
}

fn row_to_dto(row: &sqlx::sqlite::SqliteRow) -> AsyncTaskDto {
    AsyncTaskDto {
        id: row.get("id"),
        node_id: row.get("node_id"),
        actor_id: row.get("actor_id"),
        category: row.get("category"),
        title: row.get("title"),
        target: row.get("target"),
        status: row.get("status"),
        summary: row.get("summary"),
        log_text: row.get("log_text"),
        error: row.get("error"),
        created_at: row.get("created_at"),
        finished_at: row.get("finished_at"),
    }
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn task_lifecycle_persists_and_streams() {
        let db = Database::connect_in_memory().await.unwrap();
        let mgr = TaskManager::new(db);

        let created = mgr
            .create_task(None, None, "docker", "Pull nginx:alpine", Some("nginx:alpine"))
            .await
            .unwrap();
        assert_eq!(created.status, "running");

        let (snap, rx) = mgr.subscribe(&created.id).await.unwrap();
        assert_eq!(snap.id, created.id);
        let mut rx = rx.expect("active task should have broadcast rx");

        mgr.append_log(&created.id, "Pulling fs layer\n")
            .await
            .unwrap();
        mgr.finish_ok(&created.id, Some("Image up to date"))
            .await
            .unwrap();

        match rx.recv().await.unwrap() {
            TaskStreamEvent::Log { chunk, .. } => assert_eq!(chunk, "Pulling fs layer\n"),
            other => panic!("unexpected first event: {other:?}"),
        }
        match rx.recv().await.unwrap() {
            TaskStreamEvent::Done { status, summary, .. } => {
                assert_eq!(status, "success");
                assert_eq!(summary.as_deref(), Some("Image up to date"));
            }
            other => panic!("unexpected second event: {other:?}"),
        }

        let listed = mgr.list_tasks(None, 20).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].status, "success");
        assert!(listed[0].log_text.contains("Pulling fs layer"));
    }
}
