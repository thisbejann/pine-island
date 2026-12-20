//! Logs the current media session's raw timeline reports, one JSON line per poll:
//! `cargo run -p island --example timeline_probe [interval_ms]`.
//! Fields: wall-clock ms (unix), status, position/start/end s, LastUpdatedTime (unix ms),
//! a rough extrapolated position (stamp age × rate, without the core's guards on odd
//! stamps), and the title.

use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::Media::Control::*;

const WINDOWS_TO_UNIX_SECS: f64 = 11_644_473_600.0;

fn main() -> windows::core::Result<()> {
    let interval = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(100u64);
    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()?;
    if std::env::args().nth(2).as_deref() == Some("sessions") {
        for s in manager.GetSessions()? {
            let t = s.GetTimelineProperties()?;
            let title = s.TryGetMediaPropertiesAsync()?.join()?.Title()?;
            println!(
                "{} status={} pos={:.2} title={}",
                s.SourceAppUserModelId()?,
                s.GetPlaybackInfo()?.PlaybackStatus()?.0,
                t.Position()?.Duration as f64 / 1e7,
                title
            );
        }
        return Ok(());
    }
    loop {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs_f64();
        if let Ok(s) = manager.GetCurrentSession() {
            let t = s.GetTimelineProperties()?;
            let secs = |d: i64| d as f64 / 1e7;
            let pos = secs(t.Position()?.Duration);
            let start = secs(t.StartTime()?.Duration);
            let end = secs(t.EndTime()?.Duration);
            let stamped = t.LastUpdatedTime()?.UniversalTime as f64 / 1e7 - WINDOWS_TO_UNIX_SECS;
            let info = s.GetPlaybackInfo()?;
            let status = info.PlaybackStatus()?.0;
            let rate = info
                .PlaybackRate()
                .ok()
                .and_then(|r| r.Value().ok())
                .unwrap_or(f64::NAN);
            let title = s
                .TryGetMediaPropertiesAsync()?
                .join()
                .ok()
                .and_then(|p| p.Title().ok())
                .map(|t| t.to_string())
                .unwrap_or_default();
            let extrapolated = if status == 4 {
                pos - start + (now - stamped).max(0.0) * if rate.is_finite() { rate } else { 1.0 }
            } else {
                pos - start
            };
            println!(
                "{{\"wall\":{:.3},\"status\":{},\"rate\":{},\"pos\":{:.3},\"start\":{:.3},\"end\":{:.3},\"stamped\":{:.3},\"age\":{:.3},\"extrap\":{:.3},\"title\":{:?}}}",
                now, status, rate, pos, start, end, stamped, now - stamped, extrapolated, title
            );
        }
        std::thread::sleep(Duration::from_millis(interval));
    }
}
