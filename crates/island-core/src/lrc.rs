//! Synced lyrics: LRC parsing, and the title cleanup that comes before a lookup.

use std::time::Duration;

/// LRC text beyond this is not lyrics, whatever it says.
pub const MAX_LRC_BYTES: usize = 1 << 20;
/// Lines kept from one song.
pub const MAX_LINES: usize = 4000;
/// Characters kept per lyric line before the renderer's own ellipsis.
const MAX_LINE_CHARS: usize = 160;
/// Lines stamped later than the track's end by more than this are dropped.
const END_SLACK: Duration = Duration::from_secs(2);

/// One timed line. An empty `text` is a gap (an instrumental break).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub at: Duration,
    pub text: String,
}

/// Parsed synced lyrics: lines sorted by time, at most one per timestamp.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lyrics {
    lines: Vec<Line>,
}

impl Lyrics {
    /// `None` when the text holds no usable line. `duration` drops lines stamped past the end.
    pub fn parse(src: &str, duration: Option<Duration>) -> Option<Lyrics> {
        if src.len() > MAX_LRC_BYTES {
            return None;
        }
        let mut offset_ms: i64 = 0;
        let mut lines: Vec<Line> = Vec::new();
        'file: for raw in src.lines() {
            let mut rest = raw.trim_start_matches('\u{feff}').trim_start();
            let mut stamps: Vec<i64> = Vec::new();
            while let Some(tail) = rest.strip_prefix('[') {
                let Some(close) = tail.find(']') else {
                    break;
                };
                let tag = &tail[..close];
                if let Some(ms) = timestamp(tag) {
                    stamps.push(ms);
                } else if let Some(v) = tag.strip_prefix("offset:") {
                    if let Ok(ms) = v.trim().parse::<i64>() {
                        offset_ms = ms.clamp(-3_600_000, 3_600_000);
                    }
                }
                rest = tail[close + 1..].trim_start();
                if stamps.len() > 64 {
                    continue 'file;
                }
            }
            if stamps.is_empty() {
                continue;
            }
            let text = lyric_text(rest);
            for ms in stamps {
                lines.push(Line {
                    at: Duration::from_millis((ms - offset_ms).max(0) as u64),
                    text: text.clone(),
                });
                if lines.len() >= MAX_LINES * 4 {
                    break 'file;
                }
            }
        }
        if let Some(d) = duration {
            lines.retain(|l| l.at <= d + END_SLACK);
        }
        lines.sort_by_key(|l| l.at);
        // One line per timestamp: the first one with text wins.
        let mut merged: Vec<Line> = Vec::with_capacity(lines.len().min(MAX_LINES));
        for line in lines {
            match merged.last_mut() {
                Some(last) if last.at == line.at => {
                    if last.text.is_empty() {
                        last.text = line.text;
                    }
                }
                _ => merged.push(line),
            }
        }
        merged.truncate(MAX_LINES);
        merged
            .iter()
            .any(|l| !l.text.is_empty())
            .then_some(Lyrics { lines: merged })
    }

    /// The line playing at `pos`: the last one stamped at or before it.
    pub fn line_at(&self, pos: Duration) -> Option<&Line> {
        let i = self.lines.partition_point(|l| l.at <= pos);
        i.checked_sub(1).map(|i| &self.lines[i])
    }

    /// Index of the line playing at `pos`.
    pub fn current_index(&self, pos: Duration) -> Option<usize> {
        self.lines.partition_point(|l| l.at <= pos).checked_sub(1)
    }

    /// When the next line starts: the first stamp after `pos`.
    pub fn next_after(&self, pos: Duration) -> Option<Duration> {
        let i = self.lines.partition_point(|l| l.at <= pos);
        self.lines.get(i).map(|l| l.at)
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }
}

/// `mm:ss`, `mm:ss.f`, `mm:ss.ff`, `mm:ss.fff` (or `:` before the fraction), in ms.
fn timestamp(tag: &str) -> Option<i64> {
    let (min, rest) = tag.split_once(':')?;
    if min.is_empty() || min.len() > 4 || !min.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (sec, frac) = match rest.find(['.', ':']) {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (rest, ""),
    };
    if sec.is_empty() || sec.len() > 2 || !sec.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut ms = 0i64;
    for (i, d) in frac.bytes().take(3).enumerate() {
        ms += (d - b'0') as i64 * [100, 10, 1][i];
    }
    Some((min.parse::<i64>().ok()? * 60 + sec.parse::<i64>().ok()?) * 1000 + ms)
}

/// A lyric line as one line of plain text: word-timing tags dropped, whitespace collapsed.
fn lyric_text(raw: &str) -> String {
    let mut plain = String::with_capacity(raw.len());
    let mut in_tag = false;
    for c in raw.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => plain.push(c),
            _ => {}
        }
    }
    if in_tag {
        // An unclosed '<' was text, not a tag.
        plain = raw.to_string();
    }
    crate::clean_text(&plain, MAX_LINE_CHARS)
}

/// Words that mark a segment as noise by themselves.
const ANCHOR_WORDS: &[&str] = &[
    "official",
    "video",
    "audio",
    "lyric",
    "lyrics",
    "lyrical",
    "visualizer",
    "visualiser",
    "hd",
    "hq",
    "4k",
    "8k",
    "1080p",
    "720p",
    "mv",
    "m/v",
    "videoclip",
];
/// Words that are noise only beside an anchor: "Only" alone is a song title.
const FILLER_WORDS: &[&str] = &[
    "music", "clip", "song", "with", "w/", "only", "explicit", "full",
];

/// True when every word is noise and at least one is an anchor.
fn is_noise(text: &str) -> bool {
    let mut anchored = false;
    for word in text
        .split(|c: char| !(c.is_alphanumeric() || c == '/'))
        .filter(|w| !w.is_empty())
    {
        let w = word.to_lowercase();
        if ANCHOR_WORDS.contains(&w.as_str()) {
            anchored = true;
        } else if !FILLER_WORDS.contains(&w.as_str()) {
            return false;
        }
    }
    anchored
}

fn closer(open: char) -> Option<char> {
    Some(match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '【' => '】',
        '（' => '）',
        '「' => '」',
        _ => return None,
    })
}

/// A browser tab's title without its noise: "(Official Video)", "[Lyrics]", "| Official
/// Audio" and the like. Never returns an empty string for a non-empty input.
pub fn clean_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if let Some(close) = closer(chars[i]) {
            if let Some(len) = chars[i + 1..].iter().position(|&c| c == close) {
                let inner: String = chars[i + 1..i + 1 + len].iter().collect();
                if is_noise(&inner) {
                    i += len + 2;
                    out.push(' ');
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    let mut text = crate::clean_text(&out, usize::MAX);
    // Trailing " - Official Video" / " | Lyrics" segments.
    loop {
        let cut = [" - ", " | ", " – ", " — ", " ~ "]
            .iter()
            .filter_map(|sep| text.rfind(sep).map(|at| (at, sep.len())))
            .max_by_key(|&(at, _)| at);
        match cut {
            Some((at, len)) if is_noise(&text[at + len..]) => text.truncate(at),
            _ => break,
        }
    }
    let text = text.trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '|' | '–' | '—'));
    if text.is_empty() {
        crate::clean_text(raw, usize::MAX)
    } else {
        text.to_string()
    }
}

/// A channel name as an artist: "Artist - Topic" and "ArtistVEVO" lose their suffix.
pub fn clean_artist(raw: &str) -> String {
    let text = crate::clean_text(raw, usize::MAX);
    let lower = text.to_lowercase();
    let cut = if lower.ends_with(" - topic") {
        text.len() - " - topic".len()
    } else if lower.ends_with("vevo") && text.len() > 4 {
        text.len() - 4
    } else {
        text.len()
    };
    let out = text[..cut].trim();
    if out.is_empty() {
        text
    } else {
        out.to_string()
    }
}
