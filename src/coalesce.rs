//! Short-window signal coalescing: buffer signals, deduplicate rapid-fire
//! events, and apply smart cancellation rules before forwarding.

use crate::signal::{Signal, SignalEvent};
use std::collections::HashMap;
use tokio::sync::{broadcast, mpsc};

/// Key for deduplicating buffered signals within a coalesce window.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct SignalKey {
    repo: String,
    number: u64,
    signal: Signal,
}

impl SignalKey {
    fn of(event: &SignalEvent) -> Self {
        Self {
            repo: event.repo.clone(),
            number: event.number,
            signal: event.signal.clone(),
        }
    }

    fn pr_key(repo: &str, number: u64, signal: Signal) -> Self {
        Self {
            repo: repo.to_owned(),
            number,
            signal,
        }
    }
}

/// Buffers incoming signals for a configurable window, deduplicates them,
/// applies smart cancellation rules, and forwards the coalesced batch.
pub struct SignalCoalescer {
    window: std::time::Duration,
    input_tx: mpsc::UnboundedSender<SignalEvent>,
}

impl SignalCoalescer {
    /// Start a coalescer that reads from a broadcast receiver and forwards
    /// coalesced signals to `output_tx`. Returns the coalescer handle.
    pub fn start(
        window: std::time::Duration,
        mut input_rx: broadcast::Receiver<SignalEvent>,
        output_tx: broadcast::Sender<SignalEvent>,
    ) -> Self {
        let (relay_tx, mut relay_rx) = mpsc::unbounded_channel::<SignalEvent>();
        let relay_tx2 = relay_tx.clone();

        tokio::spawn(async move {
            while let Ok(event) = input_rx.recv().await {
                let _ = relay_tx2.send(event);
            }
        });

        tokio::spawn(async move {
            Self::run_loop(window, &mut relay_rx, &output_tx).await;
        });

        Self {
            window,
            input_tx: relay_tx,
        }
    }

    async fn run_loop(
        window: std::time::Duration,
        relay_rx: &mut mpsc::UnboundedReceiver<SignalEvent>,
        output_tx: &broadcast::Sender<SignalEvent>,
    ) {
        loop {
            let Some(first) = relay_rx.recv().await else {
                return;
            };
            let mut buffer = Buffer::new();
            buffer.insert(first);

            let deadline = tokio::time::Instant::now() + window;
            loop {
                tokio::select! {
                    () = tokio::time::sleep_until(deadline) => break,
                    event = relay_rx.recv() => {
                        match event {
                            Some(e) => buffer.insert(e),
                            None => {
                                buffer.flush(output_tx);
                                return;
                            }
                        }
                    }
                }
            }
            buffer.flush(output_tx);
        }
    }

    /// The configured coalesce window.
    pub const fn window(&self) -> std::time::Duration {
        self.window
    }

    /// Inject a signal directly (used in tests or when bypassing broadcast).
    pub fn send(&self, event: SignalEvent) {
        let _ = self.input_tx.send(event);
    }
}

/// Accumulates signals within one coalesce window.
struct Buffer {
    events: HashMap<SignalKey, SignalEvent>,
}

impl Buffer {
    fn new() -> Self {
        Self {
            events: HashMap::new(),
        }
    }

    fn insert(&mut self, event: SignalEvent) {
        self.apply_cancellation(&event);
        let key = SignalKey::of(&event);
        self.events.insert(key, event);
    }

    /// Smart cancellation: when a signal arrives, evict stale buffered ones
    /// for the same PR/issue.
    fn apply_cancellation(&mut self, event: &SignalEvent) {
        if event.signal == Signal::Pushed {
            let ci_failed = SignalKey::pr_key(&event.repo, event.number, Signal::CiFailed);
            let ci_green = SignalKey::pr_key(&event.repo, event.number, Signal::CiGreen);
            self.events.remove(&ci_failed);
            self.events.remove(&ci_green);
        }
    }

    fn flush(self, output_tx: &broadcast::Sender<SignalEvent>) {
        for event in self.events.into_values() {
            let _ = output_tx.send(event);
        }
    }
}

/// Build a `SignalCoalescer` wired to a scheduler's broadcast sender.
/// Returns `(coalescer, coalesced_rx)` where `coalesced_rx` carries the
/// deduplicated signals.
pub fn coalescer(
    window: std::time::Duration,
    raw_rx: broadcast::Receiver<SignalEvent>,
) -> (SignalCoalescer, broadcast::Receiver<SignalEvent>) {
    let (coalesced_tx, coalesced_rx) = broadcast::channel(256);
    let coalescer = SignalCoalescer::start(window, raw_rx, coalesced_tx);
    (coalescer, coalesced_rx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::cache::PrState;
    use crate::signal::{Signal, SignalContext, SignalEvent};
    use std::time::Duration;

    fn pr_state(number: u64) -> PrState {
        PrState {
            number,
            title: format!("PR #{number}"),
            head_sha: format!("sha-{number}"),
            ..PrState::default()
        }
    }

    fn event(signal: Signal, repo: &str, number: u64) -> SignalEvent {
        SignalEvent {
            signal,
            repo: repo.to_owned(),
            number,
            timestamp: "2026-01-01T00:00:00Z".to_owned(),
            context: SignalContext::Pr(pr_state(number)),
        }
    }

    async fn collect_events(
        rx: &mut broadcast::Receiver<SignalEvent>,
        timeout: Duration,
    ) -> Vec<SignalEvent> {
        let mut events = Vec::new();
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            tokio::select! {
                () = tokio::time::sleep_until(deadline) => break,
                result = rx.recv() => {
                    match result {
                        Ok(e) => events.push(e),
                        Err(broadcast::error::RecvError::Closed) => break,
                        Err(broadcast::error::RecvError::Lagged(_)) => {}
                    }
                }
            }
        }
        events
    }

    #[tokio::test]
    async fn forwards_signals_after_window() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let (_coalescer, mut out_rx) = coalescer(Duration::from_millis(50), raw_rx);

        let _ = raw_tx.send(event(Signal::Opened, "r", 1));
        let events = collect_events(&mut out_rx, Duration::from_millis(200)).await;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].signal, Signal::Opened);
    }

    #[tokio::test]
    async fn deduplicates_same_signal_for_same_pr() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let (_coalescer, mut out_rx) = coalescer(Duration::from_millis(50), raw_rx);

        let _ = raw_tx.send(event(Signal::NewComments, "r", 1));
        let _ = raw_tx.send(event(Signal::NewComments, "r", 1));
        let _ = raw_tx.send(event(Signal::NewComments, "r", 1));

        let events = collect_events(&mut out_rx, Duration::from_millis(200)).await;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].signal, Signal::NewComments);
    }

    #[tokio::test]
    async fn pushed_evicts_ci_failed_and_ci_green() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let (_coalescer, mut out_rx) = coalescer(Duration::from_millis(50), raw_rx);

        let _ = raw_tx.send(event(Signal::CiFailed, "r", 1));
        let _ = raw_tx.send(event(Signal::CiGreen, "r", 1));
        tokio::time::sleep(Duration::from_millis(5)).await;
        let _ = raw_tx.send(event(Signal::Pushed, "r", 1));

        let events = collect_events(&mut out_rx, Duration::from_millis(200)).await;
        let signals: Vec<_> = events.iter().map(|e| &e.signal).collect();
        assert!(signals.contains(&&Signal::Pushed));
        assert!(!signals.contains(&&Signal::CiFailed));
        assert!(!signals.contains(&&Signal::CiGreen));
    }

    #[tokio::test]
    async fn pushed_does_not_evict_ci_for_other_pr() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let (_coalescer, mut out_rx) = coalescer(Duration::from_millis(50), raw_rx);

        let _ = raw_tx.send(event(Signal::CiFailed, "r", 2));
        let _ = raw_tx.send(event(Signal::Pushed, "r", 1));

        let events = collect_events(&mut out_rx, Duration::from_millis(200)).await;
        let signals: Vec<_> = events.iter().map(|e| (&e.signal, e.number)).collect();
        assert!(signals.contains(&(&Signal::CiFailed, 2)));
        assert!(signals.contains(&(&Signal::Pushed, 1)));
    }

    #[tokio::test]
    async fn labeled_collapsed_into_one() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let (_coalescer, mut out_rx) = coalescer(Duration::from_millis(50), raw_rx);

        let _ = raw_tx.send(event(Signal::Labeled, "r", 1));
        let _ = raw_tx.send(event(Signal::Labeled, "r", 1));

        let events = collect_events(&mut out_rx, Duration::from_millis(200)).await;
        let labeled: Vec<_> = events
            .iter()
            .filter(|e| e.signal == Signal::Labeled)
            .collect();
        assert_eq!(labeled.len(), 1);
    }

    #[tokio::test]
    async fn different_prs_not_collapsed() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let (_coalescer, mut out_rx) = coalescer(Duration::from_millis(50), raw_rx);

        let _ = raw_tx.send(event(Signal::NewComments, "r", 1));
        let _ = raw_tx.send(event(Signal::NewComments, "r", 2));

        let events = collect_events(&mut out_rx, Duration::from_millis(200)).await;
        assert_eq!(events.len(), 2);
    }

    #[tokio::test]
    async fn different_repos_not_collapsed() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let (_coalescer, mut out_rx) = coalescer(Duration::from_millis(50), raw_rx);

        let _ = raw_tx.send(event(Signal::NewComments, "a/b", 1));
        let _ = raw_tx.send(event(Signal::NewComments, "c/d", 1));

        let events = collect_events(&mut out_rx, Duration::from_millis(200)).await;
        assert_eq!(events.len(), 2);
    }

    #[tokio::test]
    async fn buffer_cancellation_pushed_then_ci() {
        let buffer = &mut Buffer::new();
        buffer.insert(event(Signal::CiFailed, "r", 1));
        buffer.insert(event(Signal::CiGreen, "r", 1));
        assert_eq!(buffer.events.len(), 2);
        buffer.insert(event(Signal::Pushed, "r", 1));
        assert_eq!(buffer.events.len(), 1);
        assert!(
            buffer
                .events
                .contains_key(&SignalKey::pr_key("r", 1, Signal::Pushed))
        );
    }

    #[tokio::test]
    async fn buffer_new_comments_replaces() {
        let buffer = &mut Buffer::new();
        let first = event(Signal::NewComments, "r", 1);
        let second = SignalEvent {
            timestamp: "2026-01-01T00:01:00Z".to_owned(),
            ..event(Signal::NewComments, "r", 1)
        };
        buffer.insert(first);
        buffer.insert(second.clone());
        assert_eq!(buffer.events.len(), 1);
        let key = SignalKey::pr_key("r", 1, Signal::NewComments);
        assert_eq!(buffer.events[&key].timestamp, second.timestamp);
    }

    #[tokio::test]
    async fn buffer_labeled_replaces() {
        let buffer = &mut Buffer::new();
        buffer.insert(event(Signal::Labeled, "r", 1));
        buffer.insert(event(Signal::Labeled, "r", 1));
        assert_eq!(buffer.events.len(), 1);
    }
}
