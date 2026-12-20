//! Regression tests pinning ticket #5's acceptance behaviour, through the public
//! event / view-model API with a fake media source.

mod common;
use common::*;
use island_core::*;

#[test]
fn a_session_starts_and_title_artist_shows() {
    let mut h = Harness::new();
    h.media.play("spotify", "Teardrop", "Massive Attack");
    assert_eq!(h.pump(), [Command::Show]);
    let v = h.island.view();
    assert!(v.visible && !v.paused);
    assert_eq!(v.text, "Teardrop — Massive Attack");
    assert!(h.wakes() >= 3, "every pushed event wakes the UI thread");
}

#[test]
fn pause_dims_and_resume_undims() {
    let mut h = Harness::new();
    h.media.play("spotify", "A", "B");
    h.pump();
    h.media.state("spotify", Playback::Paused);
    assert_eq!(h.pump(), [Command::Redraw]);
    assert!(h.island.view().visible && h.island.view().paused);
    h.media.state("spotify", Playback::Playing);
    assert_eq!(h.pump(), [Command::Redraw]);
    assert!(!h.island.view().paused);
}

#[test]
fn the_session_ending_hides_the_island() {
    let mut h = Harness::new();
    h.media.play("spotify", "A", "B");
    h.pump();
    h.media.no_session();
    assert_eq!(h.pump(), [Command::Hide]);
    assert!(!h.island.view().visible);
    assert!(!h.island.has_session());
}

#[test]
fn stopping_hides_and_playing_again_shows() {
    let mut h = Harness::new();
    h.media.play("chrome", "A", "B");
    h.pump();
    h.media.state("chrome", Playback::Stopped);
    assert_eq!(h.pump(), [Command::Hide]);
    h.media.state("chrome", Playback::Playing);
    assert_eq!(h.pump(), [Command::Show]);
}

#[test]
fn the_current_session_switches_from_one_app_to_another() {
    let mut h = Harness::new();
    h.media.play("spotify", "Song", "Artist");
    h.pump();
    h.media.play("chrome", "Video", "Channel");
    assert_eq!(h.pump(), [Command::Redraw]);
    assert_eq!(h.island.view().text, "Video — Channel");
    // The old app still talks; the Island must not listen.
    h.media
        .props("spotify", Some("Song 2"), Some("Artist"), None);
    h.media.state("spotify", Playback::Paused);
    assert_eq!(h.pump(), []);
    assert_eq!(h.island.view().text, "Video — Channel");
    assert!(!h.island.view().paused);
}

#[test]
fn a_fullscreen_app_hides_the_island_and_leaving_it_brings_it_back() {
    let mut h = Harness::new();
    h.media.play("spotify", "A", "B");
    h.pump();
    h.media.fullscreen(true);
    assert_eq!(h.pump(), [Command::Hide]);
    assert!(h.island.has_session(), "the session lives on while hidden");
    h.media.fullscreen(false);
    assert_eq!(h.pump(), [Command::Show]);
    assert_eq!(h.island.view().text, "A — B");
}

#[test]
fn nothing_playing_is_nothing_to_do() {
    let mut h = Harness::new();
    assert_eq!(h.pump(), []);
    h.media.fullscreen(true);
    h.media.fullscreen(false);
    assert_eq!(h.pump(), []);
    assert!(!h.island.view().visible);
}

#[test]
fn a_monitor_covering_window_is_fullscreen_and_a_maximized_one_is_not() {
    let monitor = Rect {
        x: 0,
        y: 0,
        width: 2560,
        height: 1440,
    };
    let borderless = Rect {
        x: 0,
        y: 0,
        width: 2560,
        height: 1440,
    };
    let overscan = Rect {
        x: -8,
        y: -8,
        width: 2576,
        height: 1456,
    };
    let maximized = Rect {
        x: -8,
        y: -8,
        width: 2576,
        height: 1400,
    };
    assert!(covers_monitor(borderless, monitor));
    assert!(covers_monitor(overscan, monitor));
    assert!(!covers_monitor(maximized, monitor));
}
