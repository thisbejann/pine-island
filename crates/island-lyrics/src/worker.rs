//! Runs lookups on their own threads and pushes the answers back into the Feed.

use island_core::{Event, Feed, LookupRequest, LyricsOutcome, LyricsSource};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Lookups allowed to run at once. A skipped-through playlist asks for many; the ones
/// over the cap are answered "failed", which for a track already left behind is moot.
const MAX_IN_FLIGHT: usize = 4;

pub struct Worker {
    source: Arc<dyn LyricsSource>,
    feed: Feed,
    in_flight: Arc<AtomicUsize>,
}

impl Worker {
    pub fn new(source: Arc<dyn LyricsSource>, feed: Feed) -> Worker {
        Worker {
            source,
            feed,
            in_flight: Arc::default(),
        }
    }

    /// Starts one lookup; its answer arrives as an [`Event::Lyrics`]. Never blocks.
    pub fn lookup(&self, request: LookupRequest) {
        let answer = {
            let (feed, key) = (self.feed.clone(), request.key.clone());
            move |outcome| {
                feed.push(Event::Lyrics {
                    key: key.clone(),
                    outcome,
                })
            }
        };
        if self.in_flight.fetch_add(1, Ordering::SeqCst) >= MAX_IN_FLIGHT {
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            return answer(LyricsOutcome::Failed);
        }
        let (source, in_flight) = (self.source.clone(), self.in_flight.clone());
        let thread_answer = answer.clone();
        let spawned = std::thread::Builder::new()
            .name("lyrics".into())
            .spawn(move || {
                // A panicking source must not take the Island down with it.
                let outcome = catch_unwind(AssertUnwindSafe(|| source.fetch(&request)))
                    .unwrap_or(LyricsOutcome::Failed);
                in_flight.fetch_sub(1, Ordering::SeqCst);
                thread_answer(outcome);
            });
        if spawned.is_err() {
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            answer(LyricsOutcome::Failed);
        }
    }
}
