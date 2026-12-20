//! The Island app: draws the Island over the Bar's centre slot while a media session plays.
//!
//! `island [--fake-media "Title|Artist[|paused]"] [--fake-duration SECS] [--fake-lyrics SPEC]
//!  [--fake-log FILE] [--redraw-ms N] [--frame-log FILE]`
//! - `--fake-media` replaces Windows' media sessions with one scripted session (tests, screenshots);
//!   with it, lyrics come from `--fake-lyrics` (an LRC file, `plain:FILE`, or `none`, the default)
//!   instead of the network, and `--fake-log` records the controls the Player sent it.
//! - `--redraw-ms` redraws the view every N ms, a worst case for `tools/measure-island.ps1`.
//! - `--frame-log` appends a line per drawn frame: microseconds since start, the morph,
//!   and how long the draw took, so a test can see the morph's frame pacing.
#![windows_subsystem = "windows"]

mod fake;
mod fullscreen;
mod hooks;
mod layered;
mod maximized;
mod media;
mod pacer;
mod scene;
mod strip;
mod text;

use island_core::{island_rect, scale, Command, Event, Feed, Island, LyricsSource, Rect};
use island_lyrics::{Cached, LrcLib, Worker};
use media::Control;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize, INFINITE};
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

pub(crate) fn primary_monitor() -> (Rect, u32) {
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
const FULLSCREEN_POLL_MS: u32 = 1000;
/// Rows the lyrics list scrolls per wheel notch.
const ROWS_PER_NOTCH: i32 = 2;

/// One wake-up message in flight at most, however many events sources push.
static WAKE_PENDING: AtomicBool = AtomicBool::new(false);

/// Where the Player's seek and transport buttons go.
enum Session {
    Windows(media::Handle),
    Fake(Option<fake::FakeSession>),
}

impl Session {
    fn send(&mut self, control: Control) {
        match self {
            Session::Windows(handle) => handle.send(control),
            Session::Fake(Some(fake)) => fake.control(control),
            Session::Fake(None) => {}
        }
    }
}

struct App {
    hwnd: HWND,
    island: Island,
    surface: layered::LayeredSurface,
    watching_fullscreen: bool,
    strip: strip::Strip,
    lyrics: Worker,
    session: Session,
    /// The core's next wake-up: a Lyric line, a second of the Player, a frame of the morph.
    pacer: pacer::Pacer,
    /// Pixels per DIP, to turn a click into the core's units.
    scale: f32,
    frame_log: Option<FrameLog>,
}

/// `--frame-log`: one line per drawn frame, `micros morph draw_micros`.
struct FrameLog {
    file: std::fs::File,
    origin: Instant,
}

impl FrameLog {
    fn record(&mut self, started: Instant, morph: f32) {
        use std::io::Write;
        let _ = writeln!(
            self.file,
            "{} {:.4} {}",
            started.duration_since(self.origin).as_micros(),
            morph,
            started.elapsed().as_micros()
        );
    }
}

impl App {
    fn dispatch(&mut self, commands: Vec<Command>) {
        for command in &commands {
            match command {
                Command::Show | Command::Redraw => {
                    let started = Instant::now();
                    // A failed frame is skipped; the last good one stays on screen.
                    let _ = self.surface.draw(self.island.view());
                    if let Some(log) = &mut self.frame_log {
                        log.record(started, self.island.view().morph);
                    }
                    if *command == Command::Show {
                        unsafe {
                            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                        }
                    }
                }
                Command::Hide => unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                },
                Command::ShowStrip => self.strip.show(self.hwnd),
                Command::HideStrip => self.strip.hide(),
                Command::Wake(after) if self.island.animating() => {
                    self.pacer.wake_next_frame(*after)
                }
                Command::Wake(after) => self.pacer.wake_after(*after),
                Command::Sleep => self.pacer.cancel(),
                Command::Lookup(request) => self.lyrics.lookup(request.clone()),
                Command::Seek(to) => self.session.send(Control::Seek(*to)),
                Command::PlayPause => self.session.send(Control::PlayPause),
                Command::Next => self.session.send(Control::Next),
                Command::Previous => self.session.send(Control::Previous),
            }
        }
        // Esc and outside clicks only while the Player is open.
        match (self.island.player_open(), hooks::installed()) {
            (true, false) => hooks::install(self.hwnd),
            (false, true) => hooks::remove(),
            _ => {}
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
        // Not between the frames of the morph: trimming makes the next frame fault its pages back.
        if !commands.is_empty() && !self.island.animating() {
            trim_working_set();
        }
    }

    /// Feeds the core one event and carries out what it asks.
    fn event(&mut self, event: Event) {
        let commands = self.island.handle(event);
        self.dispatch(commands);
    }

    /// The desktop changed (a window maximized, restored, minimized, closed, the Bar
    /// restarted): tell the core what is true now.
    fn check_desktop(&mut self) {
        maximized::due();
        // Fullscreen first, so a fullscreen app never makes the strip flash.
        let commands = self
            .island
            .handle(Event::Fullscreen(fullscreen::active(self.hwnd)));
        self.dispatch(commands);
        self.event(Event::Maximized(maximized::active()));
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
    let fake_duration = flag("--fake-duration")
        .and_then(|v| v.parse::<u64>().ok())
        .map(Duration::from_secs);
    let fake_lyrics = flag("--fake-lyrics").cloned();
    let fake_log = flag("--fake-log").map(std::path::PathBuf::from);
    let frame_log = flag("--frame-log").and_then(|path| {
        Some(FrameLog {
            file: std::fs::File::create(path).ok()?,
            origin: Instant::now(),
        })
    });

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
        // A scripted session never reaches for the network unless told to.
        let source: Arc<dyn LyricsSource> = match (&fake_media, &fake_lyrics) {
            (_, Some(spec)) => Arc::new(fake::FakeLyrics::from_spec(spec)),
            (Some(_), None) => Arc::new(fake::FakeLyrics::from_spec("none")),
            (None, None) => Arc::new(lyrics_source()),
        };
        let session = match &fake_media {
            Some(spec) => Session::Fake(fake::FakeSession::start(
                &feed,
                spec,
                fake_duration,
                fake_log,
            )),
            None => Session::Windows(media::start(feed.clone())),
        };
        let wrapper = text::Wrapper::new()?;
        let mut app = App {
            hwnd,
            island: Island::new().with_measure(wrapper.clone()),
            surface: layered::LayeredSurface::new(hwnd, monitor, dpi, wrapper)?,
            watching_fullscreen: false,
            strip: strip::Strip::new(strip::Settings::from_env()),
            lyrics: Worker::new(source, feed.clone()),
            session,
            pacer: pacer::Pacer::new()?,
            scale: scale(dpi),
            frame_log,
        };
        maximized::install(hwnd);
        trim_working_set();
        if redraw_ms > 0 {
            SetTimer(Some(hwnd), REDRAW_TIMER, redraw_ms, None);
        }

        // The adapter's start-up (WinRT, first session read) is the other burst of pages.
        let mut first_wake = true;
        let mut wheel = 0i32;
        let mut msg = MSG::default();
        'run: loop {
            // One message per pass, with the wake-up checked first, so a burst of messages
            // cannot hold back a frame.
            let woke = MsgWaitForMultipleObjectsEx(
                Some(&[app.pacer.handle()]),
                INFINITE,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
            if woke == WAIT_FAILED {
                return Err(windows::core::Error::from_thread());
            }
            if woke == WAIT_OBJECT_0 {
                let commands = app.island.tick();
                app.dispatch(commands);
            }
            if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'run;
                }
                match (msg.message, msg.wParam.0) {
                    (WM_FEED, _) => {
                        WAKE_PENDING.store(false, Ordering::SeqCst);
                        let commands = app.island.pump(&feed);
                        app.dispatch(commands);
                        if std::mem::take(&mut first_wake) {
                            trim_working_set();
                        }
                    }
                    (WM_TIMER, maximized::TIMER) => app.check_desktop(),
                    (WM_TIMER, FULLSCREEN_TIMER) => app.poll_fullscreen(),
                    (WM_TIMER, REDRAW_TIMER) => {
                        if app.island.view().visible {
                            let _ = app.surface.draw(app.island.view());
                        }
                    }
                    (WM_LBUTTONDOWN, _) if msg.hwnd == hwnd => {
                        let (x, y) = (
                            (msg.lParam.0 & 0xffff) as i16 as f32,
                            ((msg.lParam.0 >> 16) & 0xffff) as i16 as f32,
                        );
                        app.event(Event::Click {
                            x: x / app.scale,
                            y: y / app.scale,
                        });
                    }
                    (WM_MOUSEWHEEL, _) if msg.hwnd == hwnd => {
                        // Touchpads send fractions of a notch: keep the remainder for the next one.
                        wheel += (msg.wParam.0 >> 16) as u16 as i16 as i32;
                        let notches = wheel / WHEEL_DELTA as i32;
                        wheel -= notches * WHEEL_DELTA as i32;
                        if notches != 0 {
                            app.event(Event::Scroll {
                                rows: -notches * ROWS_PER_NOTCH,
                            });
                        }
                    }
                    (hooks::WM_OUTSIDE_CLICK, _) => app.event(Event::OutsideClick),
                    (hooks::WM_ESCAPE, _) => app.event(Event::Escape),
                    _ => {
                        let _ = DispatchMessageW(&msg);
                    }
                }
            }
        }
        Ok(())
    }
}
