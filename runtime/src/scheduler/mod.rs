//! The tasks of the process, and how they end.

mod queue;
mod sweep;

pub use queue::{Choice, Hold, Part, Ready, Room, Wait, choose, nearest, steps_left};
pub use sweep::Sweep;

use anyhow::{Context, Result, bail};
use std::{future::Future, time::Duration};
use tokio::{task::JoinSet, time::timeout};

/// The tasks that run until the process stops.
#[derive(Default)]
pub struct Tasks {
    running: JoinSet<Result<()>>,
}

impl Tasks {
    pub fn start(&mut self, task: impl Future<Output = Result<()>> + Send + 'static) {
        self.running.spawn(task);
    }

    /// Wait for a task to end, which none does before the process stops:
    /// the reason one ended is an error.
    pub async fn failed(&mut self) -> anyhow::Error {
        match self.running.join_next().await {
            None => std::future::pending().await,
            Some(Ok(Ok(()))) => anyhow::anyhow!("a task ended while the process was running"),
            Some(Ok(Err(e))) => e,
            Some(Err(e)) => anyhow::Error::new(e).context("a task crashed"),
        }
    }

    /// Wait until every task has finished what it had, at most for `limit`;
    /// the ones left are ended. They have been told to stop before. The error
    /// is that of the first one that failed.
    pub async fn drain(mut self, limit: Duration) -> Result<()> {
        let all = async {
            let mut result = Ok(());
            while let Some(ended) = self.running.join_next().await {
                result = result.and(ended.context("a task crashed").flatten());
            }
            result
        };
        if let Ok(drained) = timeout(limit, all).await {
            return drained;
        }
        bail!(
            "{} of the tasks did not finish within {} seconds",
            self.running.len(),
            limit.as_secs()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use tokio::time::sleep;

    #[tokio::test]
    async fn drain_lets_a_task_finish() {
        let done = Arc::new(AtomicBool::new(false));
        let mut tasks = Tasks::default();
        let finished = Arc::clone(&done);
        tasks.start(async move {
            sleep(Duration::from_millis(50)).await;
            finished.store(true, Ordering::SeqCst);
            Ok(())
        });
        tasks.drain(Duration::from_secs(30)).await.unwrap();
        assert!(done.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn drain_lets_a_task_finish_when_another_fails() {
        let done = Arc::new(AtomicBool::new(false));
        let mut tasks = Tasks::default();
        let finished = Arc::clone(&done);
        tasks.start(async { bail!("disk full") });
        tasks.start(async move {
            sleep(Duration::from_millis(50)).await;
            finished.store(true, Ordering::SeqCst);
            Ok(())
        });
        let error = tasks.drain(Duration::from_secs(30)).await.unwrap_err();
        assert_eq!(error.to_string(), "disk full");
        assert!(done.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn drain_gives_up_on_a_task_that_hangs() {
        let mut tasks = Tasks::default();
        tasks.start(std::future::pending());
        let error = tasks.drain(Duration::from_millis(20)).await.unwrap_err();
        assert!(error.to_string().starts_with("1 of the tasks"), "{error}");
    }

    #[tokio::test]
    async fn a_task_that_ends_early_is_an_error() {
        let mut tasks = Tasks::default();
        tasks.start(async { bail!("port gone") });
        assert_eq!(tasks.failed().await.to_string(), "port gone");
    }
}
