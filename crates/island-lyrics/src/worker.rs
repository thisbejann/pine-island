//! Runs lookups on their own threads and pushes the answers back into the Feed.
//!
//! Only the newest request matters: an older one that has not started is dropped
//! without touching the network (the Island has moved on), and when every thread is
//! busy the newest request waits for a free one.

use island_core::{Event, Feed, LookupRequest, LyricsOutcome, LyricsSource};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Lookups allowed to run at once: a few stuck on a dead network must not eat the machine.
const MAX_IN_FLIGHT: usize = 4;

#[derive(Default)]
struct Slots {
    running: usize,
    /// The newest request, waiting for a thread to free up.
    waiting: Option<(u64, LookupRequest)>,
}

struct Shared {
    source: Arc<dyn LyricsSource>,
    feed: Feed,
    /// Number of the newest request.
    newest: AtomicU64,
    slots: Mutex<Slots>,
}

impl Shared {
    fn answer(&self, request: &LookupRequest, outcome: LyricsOutcome) {
        self.feed.push(Event::Lyrics {
            key: request.key.clone(),
            outcome,
        });
    }

    fn slots(&self) -> std::sync::MutexGuard<'_, Slots> {
        self.slots.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs `request`, then whatever is waiting, on the calling thread.
    fn run(&self, mut number: u64, mut request: LookupRequest) {
        loop {
            // A superseded request is not answered at all: the newest request is always
            // answered, and a "failed" for an older one could meet the same track asked
            // for again (A, B, A) and wrongly end its wait.
            if number == self.newest.load(Ordering::SeqCst) {
                // A panicking source must not take the Island down with it.
                let outcome = catch_unwind(AssertUnwindSafe(|| self.source.fetch(&request)))
                    .unwrap_or(LyricsOutcome::Failed);
                self.answer(&request, outcome);
            }
            let mut slots = self.slots();
            match slots.waiting.take() {
                Some((n, r)) => (number, request) = (n, r),
                None => {
                    slots.running -= 1;
                    return;
                }
            }
        }
    }
}

pub struct Worker {
    shared: Arc<Shared>,
    issued: AtomicU64,
}

impl Worker {
    pub fn new(source: Arc<dyn LyricsSource>, feed: Feed) -> Worker {
        Worker {
            shared: Arc::new(Shared {
                source,
                feed,
                newest: AtomicU64::new(0),
                slots: Mutex::default(),
            }),
            issued: AtomicU64::new(0),
        }
    }

    /// Starts one lookup; its answer arrives as an [`Event::Lyrics`]. Never blocks.
    pub fn lookup(&self, request: LookupRequest) {
        let number = self.issued.fetch_add(1, Ordering::SeqCst) + 1;
        self.shared.newest.store(number, Ordering::SeqCst);
        let mut slots = self.shared.slots();
        if slots.running >= MAX_IN_FLIGHT {
            // Every thread is busy: this one waits, and the one it replaces is moot.
            slots.waiting = Some((number, request));
            return;
        }
        slots.running += 1;
        drop(slots);
        let shared = self.shared.clone();
        let spawned = std::thread::Builder::new().name("lyrics".into()).spawn({
            let request = request.clone();
            move || shared.run(number, request)
        });
        if spawned.is_err() {
            self.shared.slots().running -= 1;
            self.shared.answer(&request, LyricsOutcome::Failed);
        }
    }
}
