//! The media adapter: Windows' global media session manager, as Island events.
//!
//! One worker thread owns every WinRT object. Change notifications (the current
//! session, its properties, its playback state) only wake it; it then reads the
//! current session afresh and pushes what it saw, so a stale notification can never
//! carry stale data.

use island_core::{Cover, Event, Feed, Playback, SessionId};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::Duration;
use windows::core::{Interface, Result};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Imaging::*;
use windows::Media::Control::*;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

/// Cover edge the adapter decodes to. The Island draws it at ~23 DIPs.
const COVER_EDGE: u32 = 64;
/// Bigger thumbnail streams, or images with a side longer than this, are not decoded.
const MAX_THUMBNAIL_BYTES: u64 = 8 << 20;
const MAX_THUMBNAIL_SIDE: u32 = 8192;
/// Notifications arrive in bursts (properties, then thumbnail, then state): wait for the end.
const SETTLE: Duration = Duration::from_millis(40);

/// What the Player asks of the current session.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Seek(Duration),
    PlayPause,
    Next,
    Previous,
}

enum Msg {
    /// Something changed: read the session again.
    Refresh,
    Control(Control),
}

/// Sends controls to the adapter's thread, which owns the session.
#[derive(Clone)]
pub struct Handle(Sender<Msg>);

impl Handle {
    pub fn send(&self, control: Control) {
        let _ = self.0.send(Msg::Control(control));
    }
}

pub fn start(feed: Feed) -> Handle {
    let (tx, rx) = channel::<Msg>();
    let own = tx.clone();
    std::thread::spawn(move || {
        let _ = run(feed, own, rx);
    });
    Handle(tx)
}

type Wake = Mutex<Sender<Msg>>;

fn run(feed: Feed, tx: Sender<Msg>, rx: Receiver<Msg>) -> Result<()> {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let wake = |tx: &Sender<Msg>| {
        let tx: Wake = Mutex::new(tx.clone());
        move || {
            let _ = tx.lock().map(|t| t.send(Msg::Refresh));
        }
    };
    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()?;
    let w = wake(&tx);
    manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        w();
        Ok(())
    }))?;
    let mut adapter = Adapter {
        manager,
        feed,
        wake_tx: tx.clone(),
        attached: None,
        cover_key: None,
        cover: None,
    };
    drop(tx);
    adapter.refresh();
    while let Some(controls) = wait(&rx) {
        for control in controls {
            adapter.control(control);
        }
        adapter.refresh();
    }
    Ok(())
}

/// Blocks until something changed, then until it has been quiet for [`SETTLE`]. The
/// controls that came in meanwhile, oldest first. `None`: nobody is listening any more.
fn wait(rx: &Receiver<Msg>) -> Option<Vec<Control>> {
    let mut controls = Vec::new();
    let mut take = |msg: Msg| {
        if let Msg::Control(c) = msg {
            controls.push(c);
        }
    };
    take(rx.recv().ok()?);
    while let Ok(msg) = rx.recv_timeout(SETTLE) {
        take(msg);
    }
    Some(controls)
}

/// What a session says about its current track.
struct Props {
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    cover: Option<Cover>,
}

struct Attached {
    session: GlobalSystemMediaTransportControlsSession,
    properties_token: i64,
    playback_token: i64,
    timeline_token: i64,
}

struct Adapter {
    manager: GlobalSystemMediaTransportControlsSessionManager,
    feed: Feed,
    wake_tx: Sender<Msg>,
    attached: Option<Attached>,
    /// "title\0artist" of the track `cover` was decoded for.
    cover_key: Option<String>,
    cover: Option<Cover>,
}

impl Adapter {
    fn refresh(&mut self) {
        let Ok(session) = self.manager.GetCurrentSession() else {
            self.detach();
            self.feed.push(Event::SessionChanged(None));
            return;
        };
        if self.attached.as_ref().map(|a| a.session.as_raw()) != Some(session.as_raw()) {
            self.attach(&session);
        }
        // A session whose owner cannot be named is still the current session.
        let id = SessionId(
            session
                .SourceAppUserModelId()
                .map(|app| app.to_string())
                .unwrap_or_default(),
        );
        self.feed.push(Event::SessionChanged(Some(id.clone())));
        if let Some(p) = self.properties(&session) {
            self.feed.push(Event::Properties {
                session: id.clone(),
                title: p.title,
                artist: p.artist,
                album: p.album,
                cover: p.cover,
            });
        }
        let state = playback(&session);
        if let Some((position, duration, rate)) = timeline(&session, state) {
            self.feed.push(Event::Timeline {
                session: id.clone(),
                position,
                duration,
                rate,
            });
        }
        self.feed.push(Event::Playback { session: id, state });
    }

    /// Does what the Player asked, on the session that is current now. A session that is
    /// gone, or an app that refuses, is a no-op: the next refresh shows what is true.
    fn control(&self, control: Control) {
        let Ok(session) = self.manager.GetCurrentSession() else {
            return;
        };
        // The operations run on; their results are what the next refresh reads back.
        match control {
            Control::Seek(to) => {
                let start = session
                    .GetTimelineProperties()
                    .and_then(|t| t.StartTime())
                    .map(|s| s.Duration.max(0))
                    .unwrap_or(0);
                let ticks = (to.as_nanos() / 100).min(i64::MAX as u128) as i64;
                let _ = session.TryChangePlaybackPositionAsync(start.saturating_add(ticks));
            }
            Control::PlayPause => drop(session.TryTogglePlayPauseAsync()),
            Control::Next => drop(session.TrySkipNextAsync()),
            Control::Previous => drop(session.TrySkipPreviousAsync()),
        }
    }

    fn attach(&mut self, session: &GlobalSystemMediaTransportControlsSession) {
        self.detach();
        let (tx1, tx2) = (
            Mutex::new(self.wake_tx.clone()),
            Mutex::new(self.wake_tx.clone()),
        );
        let properties = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
            let _ = tx1.lock().map(|t| t.send(Msg::Refresh));
            Ok(())
        }));
        let playback = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            let _ = tx2.lock().map(|t| t.send(Msg::Refresh));
            Ok(())
        }));
        let tx3 = Mutex::new(self.wake_tx.clone());
        let timeline = session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
            let _ = tx3.lock().map(|t| t.send(Msg::Refresh));
            Ok(())
        }));
        match (properties, playback, timeline) {
            (Ok(properties_token), Ok(playback_token), Ok(timeline_token)) => {
                self.attached = Some(Attached {
                    session: session.clone(),
                    properties_token,
                    playback_token,
                    timeline_token,
                });
            }
            // Partly subscribed: undo what worked so handlers never pile up.
            (properties, playback, timeline) => {
                if let Ok(token) = properties {
                    let _ = session.RemoveMediaPropertiesChanged(token);
                }
                if let Ok(token) = playback {
                    let _ = session.RemovePlaybackInfoChanged(token);
                }
                if let Ok(token) = timeline {
                    let _ = session.RemoveTimelinePropertiesChanged(token);
                }
            }
        }
        self.cover_key = None;
        self.cover = None;
    }

    fn detach(&mut self) {
        if let Some(a) = self.attached.take() {
            let _ = a.session.RemoveMediaPropertiesChanged(a.properties_token);
            let _ = a.session.RemovePlaybackInfoChanged(a.playback_token);
            let _ = a.session.RemoveTimelinePropertiesChanged(a.timeline_token);
        }
    }

    fn properties(&mut self, session: &GlobalSystemMediaTransportControlsSession) -> Option<Props> {
        let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let title = props.Title().ok().map(|s| s.to_string());
        let artist = props.Artist().ok().map(|s| s.to_string());
        let album = props.AlbumTitle().ok().map(|s| s.to_string());
        let key = format!(
            "{}\0{}",
            title.as_deref().unwrap_or(""),
            artist.as_deref().unwrap_or("")
        );
        // Reuse the decoded cover for the same track; retry while it has none, since
        // players publish the thumbnail a moment after the title.
        if self.cover_key.as_deref() != Some(&key) || self.cover.is_none() {
            self.cover = props.Thumbnail().ok().and_then(|t| decode(&t));
            self.cover_key = Some(key);
        }
        Some(Props {
            title,
            artist,
            album,
            cover: self.cover.clone(),
        })
    }
}

fn playback(session: &GlobalSystemMediaTransportControlsSession) -> Playback {
    use GlobalSystemMediaTransportControlsSessionPlaybackStatus as S;
    match session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()) {
        Ok(S::Playing) => Playback::Playing,
        Ok(S::Paused) => Playback::Paused,
        // Opened/Changing are transitions; Closed/Stopped mean nothing plays.
        Ok(S::Opened | S::Changing) => Playback::Paused,
        _ => Playback::Stopped,
    }
}

/// Seconds between 1601-01-01 (Windows `DateTime`) and 1970-01-01.
const WINDOWS_TO_UNIX_SECS: i64 = 11_644_473_600;
/// A timeline stamped longer ago than this was not kept up to date: do not extrapolate it.
const MAX_REPORT_AGE: Duration = Duration::from_secs(6 * 3600);

/// Where the song is right now: the session's last report, moved forward by the time
/// since it was stamped while playing. Also the track's length and the playback rate.
fn timeline(
    session: &GlobalSystemMediaTransportControlsSession,
    state: Playback,
) -> Option<(Duration, Option<Duration>, f64)> {
    let t = session.GetTimelineProperties().ok()?;
    let ticks = |span: windows::Foundation::TimeSpan| {
        Duration::from_nanos((span.Duration.max(0) as u64).saturating_mul(100))
    };
    let start = t.StartTime().ok().map(ticks).unwrap_or_default();
    let end = t.EndTime().ok().map(ticks).unwrap_or_default();
    let duration = end.checked_sub(start).filter(|d| !d.is_zero());
    let mut position = t
        .Position()
        .ok()
        .map(ticks)
        .unwrap_or_default()
        .saturating_sub(start);
    let rate = session
        .GetPlaybackInfo()
        .ok()
        .and_then(|i| i.PlaybackRate().ok())
        .and_then(|r| r.Value().ok())
        .filter(|r| r.is_finite() && *r > 0.0)
        .unwrap_or(1.0);
    if state == Playback::Playing {
        // Without a stamp the report is taken as it stands.
        let stamped = t.LastUpdatedTime().ok().map(|s| s.UniversalTime);
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64());
        if let (Some(stamped), Ok(now_unix)) = (stamped, now_unix) {
            let stamped_unix = stamped as f64 / 1e7 - WINDOWS_TO_UNIX_SECS as f64;
            if let Ok(age) = Duration::try_from_secs_f64(now_unix - stamped_unix) {
                if age <= MAX_REPORT_AGE {
                    position += age.mul_f64(rate);
                }
            }
        }
    }
    Some((position, duration, rate))
}

/// Decodes a thumbnail to a centre-cropped square of [`COVER_EDGE`] pixels.
/// Anything oversized, corrupt or undecodable is `None`: the Island draws its placeholder.
fn decode(thumbnail: &windows::Storage::Streams::IRandomAccessStreamReference) -> Option<Cover> {
    let stream = thumbnail.OpenReadAsync().ok()?.join().ok()?;
    if stream.Size().ok()? > MAX_THUMBNAIL_BYTES {
        return None;
    }
    let decoder = BitmapDecoder::CreateAsync(&stream).ok()?.join().ok()?;
    let (w, h) = (decoder.PixelWidth().ok()?, decoder.PixelHeight().ok()?);
    if w == 0 || h == 0 || w > MAX_THUMBNAIL_SIDE || h > MAX_THUMBNAIL_SIDE {
        return None;
    }
    // Scale the short side to the edge, then crop the middle of the long one.
    let short = w.min(h);
    let (sw, sh) = (
        (w as u64 * COVER_EDGE as u64 / short as u64).max(COVER_EDGE as u64) as u32,
        (h as u64 * COVER_EDGE as u64 / short as u64).max(COVER_EDGE as u64) as u32,
    );
    let transform = BitmapTransform::new().ok()?;
    transform.SetScaledWidth(sw).ok()?;
    transform.SetScaledHeight(sh).ok()?;
    transform
        .SetInterpolationMode(BitmapInterpolationMode::Fant)
        .ok()?;
    transform
        .SetBounds(BitmapBounds {
            X: (sw - COVER_EDGE) / 2,
            Y: (sh - COVER_EDGE) / 2,
            Width: COVER_EDGE,
            Height: COVER_EDGE,
        })
        .ok()?;
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Premultiplied,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )
        .ok()?
        .join()
        .ok()?;
    Cover::new(COVER_EDGE, pixels.DetachPixelData().ok()?.to_vec())
}
