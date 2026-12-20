//! Issue #19: timeline reports as media sessions really send them (stamped late, stamped in
//! the future, jittery, out of order, while buffering, around ads, in storms) through
//! the real Island core, the real LRCLIB client and cache, and a stub lrclib.net.
//! The song is 200 s; its lines start at 10, 20 and 30 s.

mod common;
use common::*;
use island_core::*;
use std::time::Duration;

const SONG: f64 = 200.0;

fn s(t: f64) -> Duration {
    Duration::from_secs_f64(t)
}

/// A playing song with its lyrics loaded, at song time 0, and its stub.
fn playing() -> (Rig, Stub, TempDir) {
    let stub = Stub::start(|req| match req.path.as_str() {
        "/api/get" => ok(record("Song", "Artist", SONG, Some(LRC))),
        _ => ok("[]".into()),
    });
    let cache = TempDir::new();
    let mut rig = Rig::new(&stub.url, cache.0.clone());
    rig.start("Song", "Artist", None, SONG, ms(0));
    rig.settle(secs(5));
    assert!(!rig.lyric());
    (rig, stub, cache)
}

/// Pushes what the media adapter would for one refresh: the state, then the report.
fn refresh(rig: &mut Rig, state: Playback, position: f64, stamped_ago: Option<f64>, rate: f64) {
    rig.state(state);
    rig.report(s(position), stamped_ago, SONG, rate);
    rig.pump();
}

/// Lets `by` seconds pass and returns the line shown then.
fn after(rig: &mut Rig, by: f64) -> String {
    rig.clock.advance(s(by));
    rig.tick();
    rig.text().to_string()
}

#[test]
fn a_report_stamped_a_while_ago_is_moved_on_by_that_while() {
    let (mut rig, ..) = playing();
    // Chrome stamps a report once per play or seek; it arrives much later.
    refresh(&mut rig, Playback::Playing, 5.0, Some(6.0), 1.0);
    assert_eq!(rig.text(), "First line", "5 s + 6 s since the stamp");
    assert_eq!(after(&mut rig, 8.9), "First line");
    assert_eq!(after(&mut rig, 0.2), "Second line");
    // At double speed the time since the stamp counts double.
    refresh(&mut rig, Playback::Playing, 25.0, Some(3.0), 2.0);
    assert_eq!(rig.text(), "Third line");
}

#[test]
fn a_stamp_in_the_future_is_taken_as_it_stands() {
    let (mut rig, ..) = playing();
    refresh(&mut rig, Playback::Playing, 15.0, Some(-30.0), 1.0);
    assert_eq!(rig.text(), "First line");
    assert_eq!(after(&mut rig, 4.9), "First line");
    assert_eq!(after(&mut rig, 0.2), "Second line");
}

#[test]
fn a_stamp_from_the_far_past_or_garbage_is_taken_as_it_stands() {
    for ago in [
        7.0 * 3600.0,
        1e300,
        f64::INFINITY,
        f64::NAN,
        f64::NEG_INFINITY,
    ] {
        let (mut rig, ..) = playing();
        refresh(&mut rig, Playback::Playing, 15.0, Some(ago), 1.0);
        assert_eq!(rig.text(), "First line", "stamped {ago} s ago");
        assert_eq!(after(&mut rig, 5.1), "Second line", "stamped {ago} s ago");
    }
}

#[test]
fn a_paused_report_is_not_moved_on_by_its_age() {
    let (mut rig, ..) = playing();
    refresh(&mut rig, Playback::Paused, 15.0, Some(10.0), 1.0);
    assert_eq!(rig.text(), "First line");
    assert_eq!(after(&mut rig, 60.0), "First line");
    // Resumed: the fresh report counts from its own stamp.
    refresh(&mut rig, Playback::Playing, 15.0, Some(0.5), 1.0);
    assert_eq!(after(&mut rig, 4.4), "First line");
    assert_eq!(after(&mut rig, 0.2), "Second line");
}

#[test]
fn a_report_delivered_late_cannot_pull_the_line_back() {
    let (mut rig, ..) = playing();
    refresh(&mut rig, Playback::Playing, 25.0, Some(0.0), 1.0);
    assert_eq!(rig.text(), "Second line");
    // An older report shows up after the newer one; its stamp puts it at 25 s too.
    refresh(&mut rig, Playback::Playing, 12.0, Some(13.0), 1.0);
    assert_eq!(rig.text(), "Second line");
    assert_eq!(after(&mut rig, 5.1), "Third line");
}

#[test]
fn jittery_reports_keep_the_line_that_is_playing() {
    let (mut rig, ..) = playing();
    // Reports every 0.5 s, each up to 150 ms off, around a song that really plays.
    let mut t = 0.0;
    for i in 0..80 {
        let jitter = [0.15, -0.15, 0.07, -0.1, 0.0][i % 5];
        refresh(&mut rig, Playback::Playing, t + jitter, Some(0.0), 1.0);
        let expect = match t {
            t if t < 9.8 => "Song — Artist",
            t if (10.2..19.8).contains(&t) => "First line",
            t if (20.2..29.8).contains(&t) => "Second line",
            t if t >= 30.2 => "Third line",
            _ => rig.text(),
        }
        .to_string();
        assert_eq!(rig.text(), expect, "at {t} s");
        t += 0.5;
        rig.clock.advance(s(0.5));
        rig.tick();
    }
}

#[test]
fn seeking_back_moves_the_line_back() {
    let (mut rig, ..) = playing();
    refresh(&mut rig, Playback::Playing, 35.0, Some(0.0), 1.0);
    assert_eq!(rig.text(), "Third line");
    refresh(&mut rig, Playback::Playing, 11.0, Some(0.0), 1.0);
    assert_eq!(rig.text(), "First line");
    assert_eq!(after(&mut rig, 9.1), "Second line");
}

#[test]
fn buffering_freezes_the_line_and_playback_resumes_from_the_new_report() {
    let (mut rig, ..) = playing();
    refresh(&mut rig, Playback::Playing, 18.0, Some(0.0), 1.0);
    // Buffering reads as paused (Changing/Opened): the line must not run on.
    refresh(&mut rig, Playback::Paused, 18.5, Some(0.0), 1.0);
    assert_eq!(after(&mut rig, 8.0), "First line");
    refresh(&mut rig, Playback::Playing, 18.5, Some(0.0), 1.0);
    assert_eq!(after(&mut rig, 1.4), "First line");
    assert_eq!(after(&mut rig, 0.2), "Second line");
}

#[test]
fn an_ad_in_the_middle_hands_back_to_the_right_line() {
    let (mut rig, stub, _cache) = playing();
    refresh(&mut rig, Playback::Playing, 15.0, Some(0.0), 1.0);
    assert_eq!(rig.text(), "First line");
    // The ad takes over the session with its own title and timeline.
    rig.start("Advertisement", "Brand", None, 15.0, ms(0));
    rig.settle(secs(5));
    assert_eq!(after(&mut rig, 3.0), "Advertisement — Brand");
    let fetched = stub.count();
    // The song comes back where it was; its lyrics come from the cache.
    rig.start("Song", "Artist", None, SONG, s(15.0));
    rig.settle(secs(5));
    assert_eq!(rig.text(), "First line");
    assert_eq!(after(&mut rig, 5.1), "Second line");
    assert_eq!(stub.count(), fetched, "answered from the cache");
}

#[test]
fn a_seek_storm_lands_on_the_last_position() {
    let (mut rig, ..) = playing();
    for i in 0..500u64 {
        rig.state(Playback::Playing);
        rig.report(s(((i * 7919) % 190) as f64), Some(0.0), SONG, 1.0);
    }
    rig.state(Playback::Playing);
    rig.report(s(21.0), Some(0.0), SONG, 1.0);
    rig.pump();
    assert_eq!(rig.text(), "Second line");
    assert_eq!(after(&mut rig, 9.1), "Third line");
}

#[test]
fn a_rate_change_mid_line_retimes_the_next_line() {
    let (mut rig, ..) = playing();
    refresh(&mut rig, Playback::Playing, 12.0, Some(0.0), 1.0);
    assert_eq!(after(&mut rig, 2.0), "First line");
    // At 14 s the session goes to 2x: 6 s of song left, 3 s of clock.
    refresh(&mut rig, Playback::Playing, 14.0, Some(0.0), 2.0);
    assert_eq!(after(&mut rig, 2.9), "First line");
    assert_eq!(after(&mut rig, 0.2), "Second line");
    // And to half speed: 10 s of song take 20 s.
    refresh(&mut rig, Playback::Playing, 20.4, Some(0.0), 0.5);
    assert_eq!(after(&mut rig, 19.0), "Second line");
    assert_eq!(after(&mut rig, 0.4), "Third line");
}
