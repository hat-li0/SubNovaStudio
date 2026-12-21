use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Default)]
pub struct TaskRegistry {
    tokens: Arc<RwLock<HashMap<String, CancellationToken>>>,
}

impl TaskRegistry {
    pub fn new() -> Self {
        Self {
            tokens: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn register(&self, task_id: &str) -> CancellationToken {
        let token = CancellationToken::new();
        let mut guard = self.tokens.write().await;
        guard.insert(task_id.to_string(), token.clone());
        token
    }

    pub async fn cancel(&self, task_id: &str) -> bool {
        let guard = self.tokens.read().await;
        if let Some(token) = guard.get(task_id) {
            token.cancel();
            true
        } else {
            false
        }
    }

    pub async fn is_cancelled(&self, task_id: &str) -> bool {
        let guard = self.tokens.read().await;
        guard
            .get(task_id)
            .map(|t| t.is_cancelled())
            .unwrap_or(false)
    }

    pub async fn remove(&self, task_id: &str) {
        let mut guard = self.tokens.write().await;
        guard.remove(task_id);
    }

    pub async fn get(&self, task_id: &str) -> Option<CancellationToken> {
        let guard = self.tokens.read().await;
        guard.get(task_id).cloned()
    }

    pub async fn cancel_all(&self) -> usize {
        let guard = self.tokens.read().await;
        for token in guard.values() {
            token.cancel();
        }
        guard.len()
    }

    pub async fn active_count(&self) -> usize {
        let guard = self.tokens.read().await;
        guard.values().filter(|t| !t.is_cancelled()).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cancel_all_cancels_multiple_registered_tokens() {
        let registry = TaskRegistry::new();
        let t1 = registry.register("task-1").await;
        let t2 = registry.register("task-2").await;
        let t3 = registry.register("task-3").await;

        assert_eq!(registry.active_count().await, 3);
        let cancelled = registry.cancel_all().await;
        assert_eq!(cancelled, 3);

        assert!(t1.is_cancelled());
        assert!(t2.is_cancelled());
        assert!(t3.is_cancelled());
        assert_eq!(registry.active_count().await, 0);
        assert!(registry.is_cancelled("task-1").await);
        assert!(registry.is_cancelled("task-2").await);
        assert!(registry.is_cancelled("task-3").await);
    }
}
