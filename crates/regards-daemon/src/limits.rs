//! How much agents may ask, all their connections together (ADR-0012 §5): a
//! steady rate with some room for bursts, tighter for changes than for
//! reading. Past it, requests are refused with [`codes::RATE_LIMITED`] and
//! when to try again. Counted per connection it would hold nobody back: each
//! `regards` command is a new one.
//!
//! And how many messages they may change in an hour before the person is
//! asked (§3): many small changes are a bulk change too.

use regards_ipc::protocol::{RpcError, codes, methods};
use serde_json::json;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Any request: a burst of 120, then 10 a second.
const REQUESTS: (f64, f64) = (120.0, 10.0);
/// Changes: a burst of 30, then 1 a second.
const CHANGES: (f64, f64) = (30.0, 1.0);

/// Messages agents may change within [`CHANGED_WITHIN`] before the person is asked.
const MAX_CHANGED: usize = 200;
const CHANGED_WITHIN: Duration = Duration::from_secs(60 * 60);

/// Requests that change nothing.
const READING: &[&str] = &[
    methods::HELLO,
    methods::DAEMON_HEALTH,
    methods::ACCOUNT_LIST,
    methods::MAILBOX_LIST,
    methods::MESSAGE_LIST,
    methods::SEARCH,
    methods::SEARCH_SERVER,
    methods::PEOPLE_SUGGEST,
    methods::CONTACTS_LOOKUP,
    methods::CONTACTS_SEARCH,
    methods::MESSAGE_GET,
    methods::MESSAGE_HTML,
    methods::MESSAGE_SOURCE,
    methods::ATTACHMENT_PREVIEW,
    methods::THREAD_GET,
    methods::MESSAGE_CONVERSATION_IDS,
    methods::MESSAGE_LABELS,
    methods::MESSAGE_VIEW,
    methods::SMART_OVERVIEW,
    methods::MESSAGE_EXPLAIN,
    methods::DRAFT_LIST,
    methods::DRAFT_GET,
    methods::DRAFT_CHECK,
    methods::HOLD_GET,
    methods::NOTE_LIST,
    methods::MEMORY_GET,
    methods::SERVER_STATUS,
];

/// A token bucket: `capacity` at most, refilled at `per_second`.
#[derive(Debug, Clone)]
struct Bucket {
    capacity: f64,
    per_second: f64,
    tokens: f64,
    at: Instant,
}

impl Bucket {
    fn new((capacity, per_second): (f64, f64), now: Instant) -> Self {
        Self {
            capacity,
            per_second,
            tokens: capacity,
            at: now,
        }
    }

    fn refill(&mut self, now: Instant) {
        let seconds = now.saturating_duration_since(self.at).as_secs_f64();
        self.tokens = (self.tokens + seconds * self.per_second).min(self.capacity);
        self.at = now;
    }

    /// How long until one is free, in ms, if none is now.
    fn wait(&self) -> Option<u64> {
        (self.tokens < 1.0).then(|| (((1.0 - self.tokens) / self.per_second) * 1000.0).ceil() as u64)
    }
}

/// The agents' allowance.
#[derive(Debug, Clone)]
pub(crate) struct Limits {
    requests: Bucket,
    changes: Bucket,
    /// How many messages they changed, and when: the last hour's.
    changed: VecDeque<(Instant, usize)>,
}

impl Limits {
    pub(crate) fn new() -> Self {
        let now = Instant::now();
        Self {
            requests: Bucket::new(REQUESTS, now),
            changes: Bucket::new(CHANGES, now),
            changed: VecDeque::new(),
        }
    }

    /// Whether agents may change `count` more messages without asking the
    /// person; counted if so.
    pub(crate) fn change(&mut self, count: usize) -> bool {
        self.change_at(count, Instant::now())
    }

    fn change_at(&mut self, count: usize, now: Instant) -> bool {
        while self
            .changed
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) >= CHANGED_WITHIN)
        {
            self.changed.pop_front();
        }
        let already: usize = self.changed.iter().map(|(_, count)| count).sum();
        let allowed = already + count <= MAX_CHANGED;
        if allowed && count > 0 {
            self.changed.push_back((now, count));
        }
        allowed
    }

    /// Take one request of `method`, or say when to try again.
    pub(crate) fn take(&mut self, method: &str) -> Result<(), RpcError> {
        self.take_at(method, Instant::now())
    }

    fn take_at(&mut self, method: &str, now: Instant) -> Result<(), RpcError> {
        let change = !READING.contains(&method);
        self.requests.refill(now);
        self.changes.refill(now);
        let wait = self
            .requests
            .wait()
            .or_else(|| if change { self.changes.wait() } else { None });
        if let Some(retry_after_ms) = wait {
            let mut error = RpcError::new(
                codes::RATE_LIMITED,
                format!(
                    "too many requests: try again in {:.1} s",
                    retry_after_ms as f64 / 1000.0
                ),
            );
            error.data = Some(json!({ "retry_after_ms": retry_after_ms }));
            return Err(error);
        }
        self.requests.tokens -= 1.0;
        if change {
            self.changes.tokens -= 1.0;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_small_changes_are_a_bulk_change() {
        let mut limits = Limits::new();
        let start = Instant::now();
        for _ in 0..4 {
            assert!(limits.change_at(50, start));
        }
        assert!(!limits.change_at(1, start + Duration::from_secs(60)));
        assert!(limits.change_at(0, start + Duration::from_secs(60)), "nothing changes");
        assert!(limits.change_at(200, start + CHANGED_WITHIN), "an hour later");
    }

    #[test]
    fn bursts_then_a_steady_rate_tighter_for_changes() {
        let start = Instant::now();
        let mut limits = Limits::new();
        for _ in 0..30 {
            limits.take_at(methods::MESSAGE_ARCHIVE, start).unwrap();
        }
        let refused = limits.take_at(methods::MESSAGE_ARCHIVE, start).unwrap_err();
        assert_eq!(refused.code, codes::RATE_LIMITED);
        assert_eq!(refused.data.unwrap()["retry_after_ms"], 1000);
        // Reading goes on meanwhile.
        limits.take_at(methods::SEARCH, start).unwrap();
        // A second later, one more change.
        let later = start + Duration::from_secs(1);
        limits.take_at(methods::MESSAGE_ARCHIVE, later).unwrap();
        assert!(limits.take_at(methods::MESSAGE_ARCHIVE, later).is_err());

        // Reading has its own, larger allowance.
        let mut reader = Limits::new();
        for _ in 0..120 {
            reader.take_at(methods::MESSAGE_GET, start).unwrap();
        }
        let refused = reader.take_at(methods::MESSAGE_GET, start).unwrap_err();
        assert_eq!(refused.data.unwrap()["retry_after_ms"], 100);
        assert!(
            reader
                .take_at(methods::MESSAGE_GET, start + Duration::from_millis(100))
                .is_ok()
        );
    }
}
