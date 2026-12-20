//! A fake media source wired the way the real app wires the media adapter: it holds a
//! clone of the Feed, pushes events from its own thread-agnostic API, and the test
//! plays the UI thread by pumping the Island.
#![allow(dead_code)]

use island_core::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

pub struct Harness {
    pub island: Island,
    pub media: FakeMedia,
    feed: Feed,
    wakes: Arc<AtomicUsize>,
}

#[derive(Clone)]
pub struct FakeMedia {
    feed: Feed,
}

pub fn id(s: &str) -> SessionId {
    SessionId(s.into())
}

pub fn cover(edge: u32) -> Cover {
    Cover::new(edge, vec![200; (edge * edge * 4) as usize]).unwrap()
}

impl Harness {
    pub fn new() -> Self {
        let wakes = Arc::new(AtomicUsize::new(0));
        let w = wakes.clone();
        let feed = Feed::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        });
        Harness {
            island: Island::new(),
            media: FakeMedia { feed: feed.clone() },
            feed,
            wakes,
        }
    }

    /// The UI thread's side: runs when the feed woke it.
    pub fn pump(&mut self) -> Vec<Command> {
        self.island.pump(&self.feed)
    }

    pub fn wakes(&self) -> usize {
        self.wakes.load(Ordering::SeqCst)
    }
}

impl FakeMedia {
    pub fn session(&self, app: &str) {
        self.feed.push(Event::SessionChanged(Some(id(app))));
    }
    pub fn no_session(&self) {
        self.feed.push(Event::SessionChanged(None));
    }
    pub fn props(
        &self,
        app: &str,
        title: Option<&str>,
        artist: Option<&str>,
        cover: Option<Cover>,
    ) {
        self.feed.push(Event::Properties {
            session: id(app),
            title: title.map(Into::into),
            artist: artist.map(Into::into),
            album: None,
            cover,
        });
    }
    pub fn state(&self, app: &str, state: Playback) {
        self.feed.push(Event::Playback {
            session: id(app),
            state,
        });
    }
    pub fn fullscreen(&self, on: bool) {
        self.feed.push(Event::Fullscreen(on));
    }
    /// A session starts playing a track, in the order the real adapter reports it.
    pub fn play(&self, app: &str, title: &str, artist: &str) {
        self.session(app);
        self.props(app, Some(title), Some(artist), None);
        self.state(app, Playback::Playing);
    }
}
