//! Integration + regression: the Solid strip follows "a window is maximized" through the
//! Island core like every other event, and never covers a fullscreen app.

mod common;
use common::*;
use island_core::*;

fn strip_commands(commands: &[Command]) -> Vec<&Command> {
    commands
        .iter()
        .filter(|c| matches!(c, Command::ShowStrip | Command::HideStrip))
        .collect()
}

#[test]
fn maximizing_shows_the_strip_and_restoring_hides_it() {
    let mut h = Harness::new();
    assert!(!h.island.strip_visible());

    h.media.maximized(true);
    assert_eq!(h.pump(), vec![Command::ShowStrip]);
    assert!(h.island.strip_visible());

    h.media.maximized(false);
    assert_eq!(h.pump(), vec![Command::HideStrip]);
    assert!(!h.island.strip_visible());
}

#[test]
fn the_strip_needs_no_media_session_and_does_not_disturb_the_island() {
    let mut h = Harness::new();
    h.media.maximized(true);
    h.pump();
    assert!(
        !h.island.view().visible,
        "no session: no Island, strip or not"
    );

    h.media.play("app", "Teardrop", "Massive Attack");
    let commands = h.pump();
    assert!(commands.contains(&Command::Show));
    assert!(
        strip_commands(&commands).is_empty(),
        "the strip stays as it was"
    );
    assert!(h.island.strip_visible());
}

#[test]
fn repeating_the_same_state_is_quiet_except_for_a_reassert() {
    let mut h = Harness::new();
    h.media.maximized(false);
    assert!(h.pump().is_empty(), "off while off changes nothing");

    h.media.maximized(true);
    h.pump();
    // The window layer saw the Bar come back: it says "maximized" again and the strip
    // is asked to take its place once more.
    h.media.maximized(true);
    assert_eq!(h.pump(), vec![Command::ShowStrip]);
    // Not sticky: the next unrelated event does not repeat it.
    h.media.state("app", Playback::Playing);
    assert!(strip_commands(&h.pump()).is_empty());
}

#[test]
fn a_fullscreen_app_takes_the_strip_away_and_it_returns_with_the_app_gone() {
    let mut h = Harness::new();
    h.media.maximized(true);
    h.pump();

    h.media.fullscreen(true);
    assert_eq!(h.pump(), vec![Command::HideStrip]);
    assert!(!h.island.strip_visible());

    // Still maximized underneath, even a reassert shows nothing over the fullscreen app.
    h.media.maximized(true);
    assert!(h.pump().is_empty());

    h.media.fullscreen(false);
    assert_eq!(h.pump(), vec![Command::ShowStrip]);
}

#[test]
fn fullscreen_arriving_before_maximized_never_flashes_the_strip() {
    let mut h = Harness::new();
    h.media.fullscreen(true);
    h.media.maximized(true);
    assert!(strip_commands(&h.pump()).is_empty());
    assert!(!h.island.strip_visible());
}

#[test]
fn a_burst_of_toggles_in_one_pump_ends_in_the_last_state_with_one_command_at_most() {
    let mut h = Harness::new();
    for _ in 0..50 {
        h.media.maximized(true);
        h.media.maximized(false);
    }
    assert!(h.pump().is_empty(), "ended off, started off: nothing to do");

    for _ in 0..50 {
        h.media.maximized(false);
        h.media.maximized(true);
    }
    let commands = h.pump();
    assert_eq!(strip_commands(&commands), vec![&Command::ShowStrip]);
}

#[test]
fn strip_commands_come_alongside_session_commands_in_one_batch() {
    let mut h = Harness::new();
    h.media.play("app", "Teardrop", "Massive Attack");
    h.media.maximized(true);
    let commands = h.pump();
    assert!(commands.contains(&Command::ShowStrip));
    assert!(commands.contains(&Command::Show));
}

#[test]
fn the_strip_covers_exactly_the_bars_reserved_area_at_any_scale() {
    let monitor = Rect {
        x: 0,
        y: 0,
        width: 2560,
        height: 1440,
    };
    assert_eq!(bar::RESERVED_HEIGHT, bar::TOP + bar::HEIGHT + bar::BOTTOM);
    assert_eq!(
        strip_rect(monitor, 96),
        Rect {
            x: 0,
            y: 0,
            width: 2560,
            height: 43
        }
    );
    // 150%: each part rounds on its own (8 + 50 + 8); the strip must never be shorter than the Island's bottom.
    let r = strip_rect(monitor, 144);
    assert_eq!((r.x, r.y, r.width), (0, 0, 2560));
    assert_eq!(r.height, 66); // 8 + 50 + 8
    let island = island_rect(monitor, 144);
    assert!(r.height >= island.y + island.height);
    // A monitor that is not at the origin: the strip follows it.
    let second = Rect {
        x: -1920,
        y: 200,
        width: 1920,
        height: 1080,
    };
    let r = strip_rect(second, 120);
    assert_eq!((r.x, r.y, r.width, r.height), (-1920, 200, 1920, 53));
}

#[test]
fn the_island_sits_inside_the_strip_at_every_common_scale() {
    let monitor = Rect {
        x: 0,
        y: 0,
        width: 3840,
        height: 2160,
    };
    for dpi in [96, 120, 144, 168, 192, 240] {
        let strip = strip_rect(monitor, dpi);
        let island = island_rect(monitor, dpi);
        assert!(island.y >= strip.y, "dpi {dpi}");
        assert!(
            island.y + island.height <= strip.y + strip.height,
            "dpi {dpi}"
        );
    }
}
