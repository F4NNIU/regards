//! Keeping the daemon's long-running tasks running.
//!
//! Each of them (sending, draft copies, reminders, the search index…) is a
//! loop meant to live as long as the daemon. A bug that panics in one must not
//! silently end it until the next start: it is reported and started again.

use std::future::Future;
use std::time::Duration;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;

const FIRST_PAUSE: Duration = Duration::from_secs(1);
/// A task that panics every time is tried this often at most.
const LONGEST_PAUSE: Duration = Duration::from_secs(5 * 60);

/// Run the task `start` makes, and start it again if it panics, after a pause
/// that doubles while it keeps panicking. One that returns is done. Aborting
/// the handle stops the task too.
pub(crate) fn running<F>(name: &'static str, start: impl Fn() -> F + Send + 'static) -> JoinHandle<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    tokio::spawn(async move {
        let mut pause = FIRST_PAUSE;
        loop {
            let started = Instant::now();
            // A set stops what it holds when it is dropped, so an abort reaches the task.
            let mut task = JoinSet::new();
            task.spawn(start());
            match task.join_next().await {
                Some(Err(error)) if error.is_panic() => {}
                _ => return,
            }
            if started.elapsed() > LONGEST_PAUSE {
                pause = FIRST_PAUSE;
            }
            // The panic's own text may quote mail, so only the task is named.
            tracing::error!(task = name, again_in = ?pause, "a background task crashed; starting it again");
            tokio::time::sleep(pause).await;
            pause = (pause * 2).min(LONGEST_PAUSE);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn counted(runs: &Arc<AtomicU32>) -> u32 {
        runs.fetch_add(1, Ordering::SeqCst) + 1
    }

    #[tokio::test(start_paused = true)]
    async fn a_task_that_panics_is_started_again() {
        let runs = Arc::new(AtomicU32::new(0));
        let handle = running("test", {
            let runs = Arc::clone(&runs);
            move || {
                let run = counted(&runs);
                async move { assert!(run > 2, "a bug") }
            }
        });
        handle.await.unwrap();
        assert_eq!(runs.load(Ordering::SeqCst), 3, "twice after a panic, then done");
    }

    #[tokio::test(start_paused = true)]
    async fn a_task_that_always_panics_is_not_started_in_a_tight_loop() {
        let runs = Arc::new(AtomicU32::new(0));
        let handle = running("test", {
            let runs = Arc::clone(&runs);
            move || {
                counted(&runs);
                async { panic!("a bug") }
            }
        });
        tokio::time::sleep(Duration::from_secs(60 * 60)).await;
        handle.abort();
        let runs = runs.load(Ordering::SeqCst);
        assert!((10..=25).contains(&runs), "{runs} starts in an hour");
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_the_handle_stops_the_task() {
        let held = Arc::new(());
        let handle = running("test", {
            let held = Arc::clone(&held);
            move || {
                let held = Arc::clone(&held);
                async move {
                    let _held = held;
                    std::future::pending::<()>().await;
                }
            }
        });
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(Arc::strong_count(&held), 3);
        handle.abort();
        let _ = handle.await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(Arc::strong_count(&held), 1);
    }
}
