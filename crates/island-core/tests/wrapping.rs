//! Regression tests pinning ticket #22's acceptance behaviour: in the Player a lyric line too
//! long for the width wraps to a second line instead of being cut, the row grows to fit, the
//! current line stays in the middle of the list, a click lands on the wrapped row it hit, and
//! plain lyrics wrap too. The Island keeps its one line. The font is a fake that fits 40
//! characters on a line, so a line's length says how many rows it takes.

mod common;
use common::*;
use island_core::player::{self, PlayerLyrics};
use island_core::*;

const PER_LINE: usize = 40;

fn line_of(chars: usize) -> String {
    // Words, so a break has somewhere natural to go.
    let mut s = String::new();
    while s.chars().count() < chars {
        s.push_str("word ");
    }
    s.chars()
        .take(chars)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

fn lrc(lines: &[(u32, &str)]) -> String {
    lines
        .iter()
        .map(|(t, l)| format!("[{:02}:{:02}.00]{l}\n", t / 60, t % 60))
        .collect()
}

fn rows(h: &Harness) -> Vec<Option<player::LyricRow>> {
    let PlayerLyrics::Synced(rows) = &h.player().lyrics else {
        panic!("{:?}", h.player().lyrics)
    };
    rows.clone()
}

fn open(lines: &[(u32, &str)], position: u64) -> Harness {
    let mut h = Harness::wrapping(PER_LINE);
    h.open_with_lyrics(secs(position), &lrc(lines));
    h
}

#[test]
fn a_line_too_long_for_the_width_takes_two_lines_and_a_short_one_stays_on_one() {
    let long = line_of(70);
    let h = open(&[(10, "Short"), (20, &long), (30, "Short again")], 25);
    let rows = rows(&h);
    let lines: Vec<_> = rows.iter().map(|r| r.as_ref().map(|r| r.lines)).collect();
    assert_eq!(lines, [None, Some(1), Some(2), Some(1), None], "{rows:?}");
    // The text is whole: the renderer breaks it and ends the second line in an ellipsis.
    assert_eq!(rows[2].as_ref().unwrap().text, long);
}

#[test]
fn a_line_of_three_lines_or_more_is_still_two_rows_for_the_renderer_to_end_with_an_ellipsis() {
    let h = open(&[(10, "Short"), (20, &line_of(130)), (30, "Short")], 25);
    assert_eq!(rows(&h)[2].as_ref().unwrap().lines, player::MAX_LINES);
}

#[test]
fn a_line_with_no_spaces_and_an_enormous_line_do_not_break_the_layout() {
    let url_like = "x".repeat(300);
    let cjk = "歌".repeat(200);
    let huge = line_of(5000);
    for long in [url_like, cjk, huge] {
        let h = open(&[(10, "Short"), (20, &long), (30, "Short")], 25);
        let rows = rows(&h);
        assert_eq!(rows[2].as_ref().unwrap().lines, 2);
        for rect in player::synced_layout(&rows).into_iter().flatten() {
            assert!(rect.y >= 156.0 && rect.y + rect.h <= 156.0 + player::LYRICS_HEIGHT);
        }
    }
}

#[test]
fn the_current_line_stays_centred_and_the_rows_stack_around_it_inside_the_list() {
    let long = line_of(70);
    let h = open(&[(10, "Above"), (20, &long), (30, "Below")], 25);
    let layout = player::synced_layout(&rows(&h));
    let current = layout[2].expect("the current line is shown");
    let middle = 156.0 + player::LYRICS_HEIGHT / 2.0;
    assert_eq!(current.centre().1, middle, "centred in the list");
    assert_eq!(current.h, 46.0, "its row grew");
    let above = layout[1].unwrap();
    let below = layout[3].unwrap();
    assert_eq!(
        (above.y + above.h, below.y),
        (current.y, current.y + current.h)
    );
    assert_eq!((above.h, below.h), (30.0, 30.0));
    // The rows that no longer fit whole are left out, not cut in half.
    assert!(layout[0].is_none() && layout[4].is_none(), "{layout:?}");
}

#[test]
fn a_current_line_of_one_line_keeps_the_five_rows_where_they_were() {
    let h = open(
        &[
            (10, "One"),
            (20, "Two"),
            (30, "Three"),
            (40, "Four"),
            (50, "Five"),
        ],
        31,
    );
    let layout = player::synced_layout(&rows(&h));
    for (slot, rect) in layout.iter().enumerate() {
        assert_eq!(*rect, Some(player::lyric_row(slot)), "slot {slot}");
    }
}

#[test]
fn a_click_on_the_second_line_of_a_wrapped_row_seeks_to_that_row() {
    let long = line_of(70);
    let mut h = open(&[(10, "Above"), (20, &long), (30, "Below")], 25);
    let layout = player::synced_layout(&rows(&h));
    let current = layout[2].unwrap();
    // The bottom of the wrapped row: the single-line layout put the next row there.
    let second_line = (current.x + 50.0, current.y + current.h - 4.0);
    assert!(player::lyric_row(3).contains(second_line.0, second_line.1));
    let commands = h.click(second_line);
    assert!(commands.contains(&Command::Seek(secs(20))), "{commands:?}");
}

#[test]
fn the_rows_around_a_wrapped_one_are_clicked_where_they_are_drawn() {
    let long = line_of(70);
    let mut h = open(&[(10, "Above"), (20, &long), (30, "Below")], 25);
    let layout = player::synced_layout(&rows(&h));
    let below = layout[3].unwrap();
    let commands = h.click(below.centre());
    assert!(commands.contains(&Command::Seek(secs(30))), "{commands:?}");
    let mut h = open(&[(10, "Above"), (20, &long), (30, "Below")], 25);
    let above = layout[1].unwrap();
    let commands = h.click(above.centre());
    assert!(commands.contains(&Command::Seek(secs(10))), "{commands:?}");
}

#[test]
fn a_row_that_does_not_fit_whole_takes_no_clicks() {
    let long = line_of(70);
    let mut h = open(
        &[
            (0, "Far above"),
            (10, "Above"),
            (20, &long),
            (30, "Below"),
            (40, "Far below"),
        ],
        25,
    );
    // The first list slot is where the single-line layout drew "Far above".
    let commands = h.click(player::lyric_row(0).centre());
    assert!(
        commands.iter().all(|c| !matches!(c, Command::Seek(_))),
        "{commands:?}"
    );
}

#[test]
fn plain_lyrics_wrap_and_every_line_can_be_scrolled_to() {
    let mut h = Harness::wrapping(PER_LINE);
    h.media.play("app", "Song", "Artist");
    h.media.timeline("app", secs(0), Some(secs(200)), 1.0);
    h.pump();
    let words: String = (1..=10).map(|i| format!("{} {i}\n", line_of(70))).collect();
    h.media
        .lyrics(&key("Song", "Artist", 200), LyricsOutcome::Plain(words));
    h.pump();
    h.open_player();
    let PlayerLyrics::Plain {
        rows,
        lines,
        first,
        last_first,
        total,
    } = &h.player().lyrics
    else {
        panic!("{:?}", h.player().lyrics)
    };
    // Rows of two lines are 46 tall: three fit in the list, not five.
    assert_eq!(
        (rows.len(), lines.clone(), *first, *last_first, *total),
        (3, vec![2, 2, 2], 0, 7, 10)
    );

    h.island.handle(Event::Scroll { rows: 1000 });
    let PlayerLyrics::Plain {
        rows,
        first,
        last_first,
        total,
        ..
    } = &h.player().lyrics
    else {
        unreachable!()
    };
    assert_eq!(first, last_first, "the scroll thumb is at the bottom");
    assert_eq!(
        first + rows.len(),
        *total,
        "the last line is on screen at the end"
    );
    assert!(rows.last().unwrap().ends_with(" 10"));
}

#[test]
fn plain_lines_that_fit_on_one_line_still_show_five_rows() {
    let mut h = Harness::wrapping(PER_LINE);
    h.media.play("app", "Song", "Artist");
    h.media.timeline("app", secs(0), Some(secs(200)), 1.0);
    h.pump();
    let words: String = (1..=12).map(|i| format!("line {i}\n")).collect();
    h.media
        .lyrics(&key("Song", "Artist", 200), LyricsOutcome::Plain(words));
    h.pump();
    h.open_player();
    let PlayerLyrics::Plain { rows, lines, .. } = &h.player().lyrics else {
        panic!()
    };
    assert_eq!((rows.len(), lines.as_slice()), (5, &[1usize; 5][..]));
}

#[test]
fn the_collapsed_island_keeps_one_line() {
    let long = line_of(70);
    let mut h = Harness::wrapping(PER_LINE);
    h.play_with_lyrics(secs(25), &lrc(&[(10, "Above"), (20, &long)]));
    assert_eq!(
        h.text(),
        long,
        "the Island's text is the whole line, for its own ellipsis"
    );
    assert_eq!(h.island.view().size(), (420.0, 24.0));
}
