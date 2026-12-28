pub mod copilot;
pub mod crypto;
pub mod db;
pub mod error;
pub mod hub;
pub mod models;
pub mod security;
pub mod service;
pub mod ssh;
pub mod tasks;

pub use crypto::Vault;
pub use db::Database;
pub use error::CoreError;
pub use hub::{AgentHub, ConnectedAgent};
pub use russh::ChannelMsg as SshChannelMsg;
pub use service::NodeService;
pub use tasks::{TaskManager, TaskStreamEvent};
