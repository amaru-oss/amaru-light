//! The changes that are being made.

use std::sync::Arc;
use tokio::{
    sync::RwLock,
    task::{JoinError, spawn},
};

/// Runs each change in a task of its own, so that a caller that hangs up does
/// not stop it half way. A change holds the lock for reading until it ends.
#[derive(Clone, Debug, Default)]
pub struct Changes(Arc<RwLock<()>>);

impl Changes {
    pub async fn run<T: Send + 'static>(
        &self,
        change: impl Future<Output = T> + Send + 'static,
    ) -> Result<T, JoinError> {
        let running = Arc::clone(&self.0).read_owned().await;
        let task = spawn(async move {
            let done = change.await;
            drop(running);
            done
        });
        task.await
    }

    /// Wait until every change has ended, also those that nobody waits for.
    /// Nothing may start another one.
    pub async fn finish(&self) {
        drop(self.0.write().await);
    }
}
