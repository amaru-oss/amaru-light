//! Short-window signal coalescing: buffer signals, deduplicate rapid-fire
//! events, and apply smart cancellation rules before forwarding.

use crate::scheduler::log;
use crate::signal::{Signal, SignalEvent};
use std::collections::HashMap;
use tokio::sync::broadcast;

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

    #[cfg(test)]
    fn pr_key(repo: &str, number: u64, signal: Signal) -> Self {
        Self {
            repo: repo.to_owned(),
            number,
            signal,
        }
    }
}

/// Spawns a task that reads signals from `input_rx`, buffers them for
/// `window`, and forwards the coalesced batch to `output_tx`.
pub fn start(
    window: std::time::Duration,
    input_rx: broadcast::Receiver<SignalEvent>,
    output_tx: broadcast::Sender<SignalEvent>,
) {
    tokio::spawn(async move {
        run_loop(window, input_rx, &output_tx).await;
    });
}

async fn run_loop(
    window: std::time::Duration,
    mut rx: broadcast::Receiver<SignalEvent>,
    output_tx: &broadcast::Sender<SignalEvent>,
) {
    loop {
        let Some(first) = recv_next(&mut rx).await else {
            return;
        };
        let mut buffer = Buffer::new();
        buffer.insert(first);
        if !fill_window(window, &mut rx, &mut buffer).await {
            buffer.flush(output_tx);
            return;
        }
        buffer.flush(output_tx);
    }
}

/// Wait for the next event, logging and skipping `Lagged` errors.
/// Returns `None` only when the channel is closed.
async fn recv_next(rx: &mut broadcast::Receiver<SignalEvent>) -> Option<SignalEvent> {
    loop {
        match rx.recv().await {
            Ok(event) => return Some(event),
            Err(broadcast::error::RecvError::Lagged(n)) => {
                log(&format!("coalescer lagged, {n} signals dropped"));
            }
            Err(broadcast::error::RecvError::Closed) => return None,
        }
    }
}

/// Collect events into `buffer` until the window expires.
/// Returns `false` when the channel closes mid-window.
async fn fill_window(
    window: std::time::Duration,
    rx: &mut broadcast::Receiver<SignalEvent>,
    buffer: &mut Buffer,
) -> bool {
    let deadline = tokio::time::Instant::now() + window;
    loop {
        tokio::select! {
            () = tokio::time::sleep_until(deadline) => return true,
            result = rx.recv() => match result {
                Ok(e) => buffer.insert(e),
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    log(&format!("coalescer lagged, {n} signals dropped"));
                }
                Err(broadcast::error::RecvError::Closed) => return false,
            },
        }
    }
}

/// Accumulates signals within one coalesce window, preserving insertion
/// order so that dispatch sees signals in the sequence they arrived.
struct Buffer {
    order: Vec<SignalKey>,
    events: HashMap<SignalKey, SignalEvent>,
}

impl Buffer {
    fn new() -> Self {
        Self {
            order: Vec::new(),
            events: HashMap::new(),
        }
    }

    fn insert(&mut self, event: SignalEvent) {
        self.apply_cancellation(&event);
        let key = SignalKey::of(&event);
        if self.events.insert(key.clone(), event).is_none() {
            self.order.push(key);
        }
    }

    fn apply_cancellation(&mut self, event: &SignalEvent) {
        if event.signal == Signal::Pushed {
            self.remove_key(&SignalKey::of(&SignalEvent {
                signal: Signal::CiFailed,
                ..event.clone()
            }));
            self.remove_key(&SignalKey::of(&SignalEvent {
                signal: Signal::CiGreen,
                ..event.clone()
            }));
        }
    }

    fn remove_key(&mut self, key: &SignalKey) {
        if self.events.remove(key).is_some() {
            self.order.retain(|k| k != key);
        }
    }

    fn flush(self, output_tx: &broadcast::Sender<SignalEvent>) {
        for key in &self.order {
            if let Some(event) = self.events.get(key) {
                let _ = output_tx.send(event.clone());
            }
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.events.len()
    }
}

/// Build a coalescer wired to a broadcast sender.
/// Returns a receiver that carries the deduplicated signals.
pub fn coalescer(
    window: std::time::Duration,
    raw_rx: broadcast::Receiver<SignalEvent>,
) -> broadcast::Receiver<SignalEvent> {
    let (coalesced_tx, coalesced_rx) = broadcast::channel(256);
    start(window, raw_rx, coalesced_tx);
    coalesced_rx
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

    #[tokio::test(start_paused = true)]
    async fn forwards_signals_after_window() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let mut out_rx = coalescer(Duration::from_secs(10), raw_rx);

        let _ = raw_tx.send(event(Signal::Opened, "r", 1));
        let events = collect_events(&mut out_rx, Duration::from_secs(20)).await;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].signal, Signal::Opened);
    }

    #[tokio::test(start_paused = true)]
    async fn deduplicates_same_signal_for_same_pr() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let mut out_rx = coalescer(Duration::from_secs(10), raw_rx);

        let _ = raw_tx.send(event(Signal::NewComments, "r", 1));
        let _ = raw_tx.send(event(Signal::NewComments, "r", 1));
        let _ = raw_tx.send(event(Signal::NewComments, "r", 1));

        let events = collect_events(&mut out_rx, Duration::from_secs(20)).await;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].signal, Signal::NewComments);
    }

    #[tokio::test(start_paused = true)]
    async fn pushed_evicts_ci_failed_and_ci_green() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let mut out_rx = coalescer(Duration::from_secs(10), raw_rx);

        let _ = raw_tx.send(event(Signal::CiFailed, "r", 1));
        let _ = raw_tx.send(event(Signal::CiGreen, "r", 1));
        tokio::task::yield_now().await;
        let _ = raw_tx.send(event(Signal::Pushed, "r", 1));

        let events = collect_events(&mut out_rx, Duration::from_secs(20)).await;
        let signals: Vec<_> = events.iter().map(|e| &e.signal).collect();
        assert!(signals.contains(&&Signal::Pushed));
        assert!(!signals.contains(&&Signal::CiFailed));
        assert!(!signals.contains(&&Signal::CiGreen));
    }

    #[tokio::test(start_paused = true)]
    async fn pushed_does_not_evict_ci_for_other_pr() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let mut out_rx = coalescer(Duration::from_secs(10), raw_rx);

        let _ = raw_tx.send(event(Signal::CiFailed, "r", 2));
        let _ = raw_tx.send(event(Signal::Pushed, "r", 1));

        let events = collect_events(&mut out_rx, Duration::from_secs(20)).await;
        let signals: Vec<_> = events.iter().map(|e| (&e.signal, e.number)).collect();
        assert!(signals.contains(&(&Signal::CiFailed, 2)));
        assert!(signals.contains(&(&Signal::Pushed, 1)));
    }

    #[tokio::test(start_paused = true)]
    async fn labeled_collapsed_into_one() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let mut out_rx = coalescer(Duration::from_secs(10), raw_rx);

        let _ = raw_tx.send(event(Signal::Labeled, "r", 1));
        let _ = raw_tx.send(event(Signal::Labeled, "r", 1));

        let events = collect_events(&mut out_rx, Duration::from_secs(20)).await;
        let labeled: Vec<_> = events
            .iter()
            .filter(|e| e.signal == Signal::Labeled)
            .collect();
        assert_eq!(labeled.len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn different_prs_not_collapsed() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let mut out_rx = coalescer(Duration::from_secs(10), raw_rx);

        let _ = raw_tx.send(event(Signal::NewComments, "r", 1));
        let _ = raw_tx.send(event(Signal::NewComments, "r", 2));

        let events = collect_events(&mut out_rx, Duration::from_secs(20)).await;
        assert_eq!(events.len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn different_repos_not_collapsed() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let mut out_rx = coalescer(Duration::from_secs(10), raw_rx);

        let _ = raw_tx.send(event(Signal::NewComments, "a/b", 1));
        let _ = raw_tx.send(event(Signal::NewComments, "c/d", 1));

        let events = collect_events(&mut out_rx, Duration::from_secs(20)).await;
        assert_eq!(events.len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn preserves_insertion_order() {
        let (raw_tx, raw_rx) = broadcast::channel(64);
        let mut out_rx = coalescer(Duration::from_secs(10), raw_rx);

        let _ = raw_tx.send(event(Signal::Opened, "r", 1));
        let _ = raw_tx.send(event(Signal::CiFailed, "r", 1));
        let _ = raw_tx.send(event(Signal::NewComments, "r", 1));

        let events = collect_events(&mut out_rx, Duration::from_secs(20)).await;
        let signals: Vec<_> = events.iter().map(|e| e.signal.clone()).collect();
        assert_eq!(
            signals,
            [Signal::Opened, Signal::CiFailed, Signal::NewComments]
        );
    }

    #[test]
    fn buffer_cancellation_pushed_then_ci() {
        let buffer = &mut Buffer::new();
        buffer.insert(event(Signal::CiFailed, "r", 1));
        buffer.insert(event(Signal::CiGreen, "r", 1));
        assert_eq!(buffer.len(), 2);
        buffer.insert(event(Signal::Pushed, "r", 1));
        assert_eq!(buffer.len(), 1);
        assert!(
            buffer
                .events
                .contains_key(&SignalKey::pr_key("r", 1, Signal::Pushed))
        );
    }

    #[test]
    fn buffer_new_comments_replaces() {
        let buffer = &mut Buffer::new();
        let first = event(Signal::NewComments, "r", 1);
        let second = SignalEvent {
            timestamp: "2026-01-01T00:01:00Z".to_owned(),
            ..event(Signal::NewComments, "r", 1)
        };
        buffer.insert(first);
        buffer.insert(second.clone());
        assert_eq!(buffer.len(), 1);
        let key = SignalKey::pr_key("r", 1, Signal::NewComments);
        assert_eq!(buffer.events[&key].timestamp, second.timestamp);
    }

    #[test]
    fn buffer_labeled_replaces() {
        let buffer = &mut Buffer::new();
        buffer.insert(event(Signal::Labeled, "r", 1));
        buffer.insert(event(Signal::Labeled, "r", 1));
        assert_eq!(buffer.len(), 1);
    }
}
