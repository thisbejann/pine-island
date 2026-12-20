//! The Island app: draws the Island over the Bar's centre slot while a media session plays.
//!
//! `island [--fake-media "Title|Artist[|paused]"] [--redraw-ms N]`
//! - `--fake-media` replaces Windows' media sessions with one scripted session (tests, screenshots).
//! - `--redraw-ms` redraws the view every N ms, a worst case for `tools/measure-island.ps1`.
#![windows_subsystem = "windows"]

mod fullscreen;
mod layered;
mod media;
mod scene;

use island_core::{island_rect, Command, Event, Feed, Island, Playback, Rect, SessionId};
use island_lyrics::{Cached, LrcLib, Worker};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows::core::{w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// LRCLIB behind the disk cache in `%LOCALAPPDATA%\pine-island\lyrics`.
fn lyrics_source() -> Cached<LrcLib> {
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("pine-island")
        .join("lyrics");
    Cached::new(LrcLib::public(), dir)
}

fn primary_monitor() -> (Rect, u32) {
    unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dpi, mut _y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut _y);
        let r = info.rcMonitor;
        (
            Rect {
                x: r.left,
                y: r.top,
                width: r.right - r.left,
                height: r.bottom - r.top,
            },
            dpi,
        )
    }
}

const WM_FEED: u32 = WM_APP + 1;
const REDRAW_TIMER: usize = 1;
const FULLSCREEN_TIMER: usize = 2;
/// One-shot: the next Lyric line starts.
const LYRIC_TIMER: usize = 3;
const FULLSCREEN_POLL_MS: u32 = 1000;

/// One wake-up message in flight at most, however many events sources push.
static WAKE_PENDING: AtomicBool = AtomicBool::new(false);

struct App {
    hwnd: HWND,
    island: Island,
    surface: layered::LayeredSurface,
    watching_fullscreen: bool,
    lyrics: Worker,
}

impl App {
    fn dispatch(&mut self, commands: Vec<Command>) {
        for command in &commands {
            match command {
                Command::Show | Command::Redraw => {
                    // A failed frame is skipped; the last good one stays on screen.
                    let _ = self.surface.draw(self.island.view());
                    if *command == Command::Show {
                        unsafe {
                            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                        }
                    }
                }
                Command::Hide => unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                },
                Command::Wake(after) => unsafe {
                    let ms = after.as_millis().clamp(1, u32::MAX as u128) as u32;
                    SetTimer(Some(self.hwnd), LYRIC_TIMER, ms, None);
                },
                Command::Sleep => unsafe {
                    let _ = KillTimer(Some(self.hwnd), LYRIC_TIMER);
                },
                Command::Lookup(request) => self.lyrics.lookup(request.clone()),
            }
        }
        // Only look for fullscreen apps while there is something to hide.
        let wanted = self.island.has_session();
        if wanted != self.watching_fullscreen {
            self.watching_fullscreen = wanted;
            unsafe {
                if wanted {
                    SetTimer(Some(self.hwnd), FULLSCREEN_TIMER, FULLSCREEN_POLL_MS, None);
                } else {
                    let _ = KillTimer(Some(self.hwnd), FULLSCREEN_TIMER);
                }
            }
            if wanted {
                self.poll_fullscreen();
            }
        }
        if !commands.is_empty() {
            trim_working_set();
        }
    }

    fn poll_fullscreen(&mut self) {
        let commands = self
            .island
            .handle(Event::Fullscreen(fullscreen::active(self.hwnd)));
        if !commands.is_empty() {
            self.dispatch(commands);
        }
    }
}

/// Start-up and decoding touch pages drawing never needs again; drop them now instead
/// of waiting for memory pressure (ADR 0002).
fn trim_working_set() {
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
    };
    let redraw_ms: u32 = flag("--redraw-ms")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let fake_media = flag("--fake-media").cloned();

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None)?;
        let class = w!("PineIsland");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });

        let (monitor, dpi) = primary_monitor();
        let rect = island_rect(monitor, dpi);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            class,
            w!("Pine Island"),
            WS_POPUP,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            None,
            None,
            Some(instance.into()),
            None,
        )?;

        // Sources run on other threads and only know the window as a number.
        let raw = hwnd.0 as isize;
        let feed = Feed::new(move || {
            if !WAKE_PENDING.swap(true, Ordering::SeqCst) {
                let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_FEED, WPARAM(0), LPARAM(0));
            }
        });
        let mut app = App {
            hwnd,
            island: Island::new(),
            surface: layered::LayeredSurface::new(hwnd, rect, dpi)?,
            watching_fullscreen: false,
            lyrics: Worker::new(Arc::new(lyrics_source()), feed.clone()),
        };
        match fake_media {
            Some(spec) => fake_session(&feed, &spec),
            None => media::start(feed.clone()),
        }
        trim_working_set();
        if redraw_ms > 0 {
            SetTimer(Some(hwnd), REDRAW_TIMER, redraw_ms, None);
        }

        // The adapter's start-up (WinRT, first session read) is the other burst of pages.
        let mut first_wake = true;
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            match (msg.message, msg.wParam.0) {
                (WM_FEED, _) => {
                    WAKE_PENDING.store(false, Ordering::SeqCst);
                    let commands = app.island.pump(&feed);
                    app.dispatch(commands);
                    if std::mem::take(&mut first_wake) {
                        trim_working_set();
                    }
                }
                (WM_TIMER, FULLSCREEN_TIMER) => app.poll_fullscreen(),
                (WM_TIMER, LYRIC_TIMER) => {
                    let _ = KillTimer(Some(hwnd), LYRIC_TIMER);
                    let commands = app.island.tick();
                    app.dispatch(commands);
                }
                (WM_TIMER, REDRAW_TIMER) => {
                    if app.island.view().visible {
                        let _ = app.surface.draw(app.island.view());
                    }
                }
                _ => {
                    let _ = DispatchMessageW(&msg);
                }
            }
        }
        Ok(())
    }
}

/// `"Title|Artist"` or `"Title|Artist|paused"`: one scripted session. `"none"`: no session.
fn fake_session(feed: &Feed, spec: &str) {
    if spec == "none" {
        feed.push(Event::SessionChanged(None));
        return;
    }
    let mut parts = spec.split('|');
    let id = SessionId("fake".into());
    feed.push(Event::SessionChanged(Some(id.clone())));
    feed.push(Event::Properties {
        session: id.clone(),
        title: parts.next().map(Into::into),
        artist: parts.next().map(Into::into),
        album: None,
        cover: None,
    });
    feed.push(Event::Playback {
        session: id,
        state: if parts.next() == Some("paused") {
            Playback::Paused
        } else {
            Playback::Playing
        },
    });
}
