//! The lyrics adapter: looks tracks up on LRCLIB, caches answers on disk, and runs the
//! lookups off the UI thread. Everything here sits behind [`island_core::LyricsSource`].

mod cache;
mod lrclib;
mod worker;

pub use cache::Cached;
pub use lrclib::{Limits, LrcLib};
pub use worker::Worker;
