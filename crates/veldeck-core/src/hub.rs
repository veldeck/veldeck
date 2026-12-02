use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::{RwLock, oneshot};
use veldeck_proto::v1::CapabilityMode;
use veldeck_wire::MuxHandle;

#[derive(Clone)]
pub struct ConnectedAgent {
    pub node_id: String,
    pub ed25519_pk: String,
    pub capability_mode: CapabilityMode,
    pub mux: MuxHandle,
    disconnect_tx: Arc<tokio::sync::Mutex<Option<oneshot::Sender<()>>>>,
}

impl ConnectedAgent {
    pub async fn force_disconnect(&self) {
        if let Some(tx) = self.disconnect_tx.lock().await.take() {
            let _ = tx.send(());
        }
    }
}

/// Concurrent in-memory registry of live reverse-tunnel agents connected to the server.
#[derive(Clone, Default)]
pub struct AgentHub {
    agents: Arc<RwLock<HashMap<String, ConnectedAgent>>>,
}

impl AgentHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn register(
        &self,
        node_id: String,
        ed25519_pk: String,
        capability_mode: CapabilityMode,
        mux: MuxHandle,
    ) -> oneshot::Receiver<()> {
        let (tx, rx) = oneshot::channel();
        let entry = ConnectedAgent {
            node_id: node_id.clone(),
            ed25519_pk,
            capability_mode,
            mux,
            disconnect_tx: Arc::new(tokio::sync::Mutex::new(Some(tx))),
        };
        let previous = self.agents.write().await.insert(node_id, entry);
        if let Some(prev) = previous {
            prev.force_disconnect().await;
        }
        rx
    }

    pub async fn unregister(&self, node_id: &str) {
        self.agents.write().await.remove(node_id);
    }

    pub async fn kick(&self, node_id: &str) {
        if let Some(agent) = self.agents.write().await.remove(node_id) {
            agent.force_disconnect().await;
        }
    }

    pub async fn get(&self, node_id: &str) -> Option<ConnectedAgent> {
        self.agents.read().await.get(node_id).cloned()
    }

    pub async fn online_count(&self) -> usize {
        self.agents.read().await.len()
    }
}
