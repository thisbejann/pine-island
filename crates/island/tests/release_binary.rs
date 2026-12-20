//! Integration/regression on the release binary, with a scripted session (`--fake-media`)
//! so the real machine's media never matters: the Island window sits where the Bar expects
//! it, with the styles that keep it out of the way, quits on WM_CLOSE, has no window while
//! nothing plays, and hides for a fullscreen app.

use island_core::{scale, Rect};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn primary_monitor() -> (Rect, u32) {
    unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        assert!(GetMonitorInfoW(monitor, &mut info).as_bool());
        let (mut dpi, mut _y) = (0, 0);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut _y).unwrap();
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

/// Kills island.exe if the test fails before it quits, so it never outlives the run.
struct KillOnDrop(Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

fn wait_for<T>(what: &str, mut poll: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(v) = poll() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Tests share the desktop (foreground window, fullscreen), so they run one at a time.
fn desktop() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn launch(args: &[&str]) -> KillOnDrop {
    static BUILD: Once = Once::new();
    BUILD.call_once(|| {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let build = Command::new(&cargo)
            .args(["build", "--release", "-p", "island"])
            .current_dir(root())
            .status()
            .expect("spawn cargo");
        assert!(build.success(), "release build failed");
    });
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    KillOnDrop(
        Command::new(root().join("target/release/island.exe"))
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run island.exe"),
    )
}

/// The child's Island window, shown or not. Another Island app (the user's own) may be
/// running, so match on the process.
fn island_window(child: &Child) -> HWND {
    wait_for("the Island window", || unsafe {
        let mut after = None;
        loop {
            let hwnd = FindWindowExW(None, after, w!("PineIsland"), None).ok()?;
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == child.id() {
                return Some(hwnd);
            }
            after = Some(hwnd);
        }
    })
}

fn visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd).as_bool() }
}

fn quit(mut island: KillOnDrop, hwnd: HWND) {
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap() };
    let child = &mut island.0;
    let status = wait_for("island.exe to exit", || child.try_wait().unwrap());
    assert!(status.success(), "island exited with {status}");
    let mut out = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
    child.stderr.take().unwrap().read_to_end(&mut out).unwrap();
    assert!(out.is_empty(), "binary must be silent");
}

/// A borderless window over the whole primary monitor, in front, until dropped.
struct FullscreenApp {
    hwnd: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl FullscreenApp {
    fn open() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || unsafe {
            let (monitor, _) = primary_monitor();
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST,
                w!("STATIC"),
                w!("fake fullscreen app"),
                WS_POPUP | WS_VISIBLE,
                monitor.x,
                monitor.y,
                monitor.width,
                monitor.height,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            // Windows only lets the foreground process take the foreground; a tap on Alt
            // makes this process eligible.
            keybd_event(VK_MENU.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
            keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            let _ = SetForegroundWindow(hwnd);
            tx.send(hwnd.0 as isize).unwrap();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = DispatchMessageW(&msg);
            }
        });
        FullscreenApp {
            hwnd: rx.recv().unwrap(),
            thread: Some(thread),
        }
    }
}

impl Drop for FullscreenApp {
    fn drop(&mut self) {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.hwnd as *mut _)),
                WM_CLOSE,
                WPARAM(0),
                LPARAM(0),
            );
            let _ = DestroyWindow(HWND(self.hwnd as *mut _));
            let _ = PostThreadMessageW(
                GetWindowThreadProcessId(HWND(self.hwnd as *mut _), None),
                WM_QUIT,
                WPARAM(0),
                LPARAM(0),
            );
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[test]
fn island_window_sits_over_the_bar_and_quits_on_close() {
    let _desktop = desktop();
    let island = launch(&["--fake-media", "Teardrop|Massive Attack"]);
    let hwnd = wait_for("the Island window to show", || {
        Some(island_window(&island.0)).filter(|h| visible(*h))
    });

    unsafe {
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
        for (flag, name) in [
            (WS_EX_TOPMOST, "topmost"),
            (WS_EX_NOACTIVATE, "non-activating"),
            (WS_EX_TOOLWINDOW, "a tool window (no taskbar button)"),
            (WS_EX_LAYERED, "layered"),
        ] {
            assert!(ex.contains(flag), "Island window must be {name}: {ex:?}");
        }
        assert!(
            !ex.contains(WS_EX_APPWINDOW),
            "Island window must not force a taskbar button"
        );
        let style = WINDOW_STYLE(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32);
        assert!(
            style.contains(WS_POPUP),
            "Island window must be a borderless popup"
        );
        assert_ne!(
            GetForegroundWindow(),
            hwnd,
            "Island window must not take focus"
        );

        let (monitor, dpi) = primary_monitor();
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).unwrap();
        let actual = Rect {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
        };
        // The prototype's Island: 420x33 DIPs, 10 DIPs from the top, centred.
        let px = |dips: f32| (dips * scale(dpi)).round() as i32;
        assert_eq!(
            (actual.width, actual.height),
            (px(420.0), px(33.0)),
            "{actual:?}"
        );
        assert_eq!(actual.y, monitor.y + px(5.0), "{actual:?}");
        let centre = monitor.x * 2 + monitor.width;
        assert!(
            (actual.x * 2 + actual.width - centre).abs() <= 1,
            "Island must be centred: {actual:?}"
        );
    }
    quit(island, hwnd);
}

#[test]
fn there_is_no_island_while_nothing_plays() {
    let _desktop = desktop();
    let island = launch(&["--fake-media", "none"]);
    let hwnd = island_window(&island.0);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!visible(hwnd), "no session means no Island on screen");
    quit(island, hwnd);
}

#[test]
fn a_paused_session_still_shows_the_island() {
    let _desktop = desktop();
    let island = launch(&["--fake-media", "Teardrop|Massive Attack|paused"]);
    let hwnd = wait_for("the Island window to show", || {
        Some(island_window(&island.0)).filter(|h| visible(*h))
    });
    quit(island, hwnd);
}

#[test]
fn the_island_hides_for_a_fullscreen_app_and_returns_afterwards() {
    let _desktop = desktop();
    let island = launch(&["--fake-media", "Teardrop|Massive Attack"]);
    let hwnd = wait_for("the Island window to show", || {
        Some(island_window(&island.0)).filter(|h| visible(*h))
    });
    let app = FullscreenApp::open();
    wait_for("the Island to hide", || (!visible(hwnd)).then_some(()));
    drop(app);
    wait_for("the Island to return", || visible(hwnd).then_some(()));
    quit(island, hwnd);
}

// ---- the Player: real clicks and keys on the release binary ----

use island_core::player;

fn window_rect(hwnd: HWND) -> Rect {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).unwrap() };
    Rect {
        x: r.left,
        y: r.top,
        width: r.right - r.left,
        height: r.bottom - r.top,
    }
}

fn px(dips: f32) -> i32 {
    let (_, dpi) = primary_monitor();
    (dips * scale(dpi)).round() as i32
}

/// A real left click at a screen point, through the input queue.
fn click_at(x: i32, y: i32) {
    let button = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    unsafe {
        SetCursorPos(x, y).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        SendInput(
            &[button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)],
            size_of::<INPUT>() as i32,
        );
    }
}

/// A click on the point `(x, y)` DIPs of the Island window.
fn click_in(hwnd: HWND, at: (f32, f32)) {
    let r = window_rect(hwnd);
    click_at(r.x + px(at.0), r.y + px(at.1));
}

fn press_escape() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_ESCAPE,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    unsafe {
        SendInput(
            &[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)],
            size_of::<INPUT>() as i32,
        );
    }
}

/// An ordinary window with the focus, standing in for whatever app the user was in.
struct OtherApp {
    hwnd: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl OtherApp {
    /// At `(left, top)` of the monitor, 300 by 200 pixels.
    fn open(left: i32, top: i32) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || unsafe {
            let (monitor, _) = primary_monitor();
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("some other app"),
                WS_POPUP | WS_VISIBLE,
                monitor.x + left,
                monitor.y + top,
                300,
                200,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            keybd_event(VK_MENU.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
            keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            let _ = SetForegroundWindow(hwnd);
            tx.send(hwnd.0 as isize).unwrap();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = DispatchMessageW(&msg);
            }
        });
        let app = OtherApp {
            hwnd: rx.recv().unwrap(),
            thread: Some(thread),
        };
        wait_for("the other app to take the focus", || {
            (unsafe { GetForegroundWindow() } == app.hwnd()).then_some(())
        });
        app
    }

    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }

    /// The middle of the window, in screen pixels.
    fn centre(&self) -> (i32, i32) {
        let r = window_rect(self.hwnd());
        (r.x + r.width / 2, r.y + r.height / 2)
    }
}

impl Drop for OtherApp {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd());
            let _ = PostThreadMessageW(
                GetWindowThreadProcessId(self.hwnd(), None),
                WM_QUIT,
                WPARAM(0),
                LPARAM(0),
            );
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

const SONG_LRC: &str = "[00:10.00]First line\n[00:20.00]Second line\n[00:30.00]Third line\n";

/// A scripted Island with lyrics, logging what the Player sends it.
struct Rig {
    island: KillOnDrop,
    hwnd: HWND,
    log: std::path::PathBuf,
    frames: std::path::PathBuf,
    dir: std::path::PathBuf,
}

impl Rig {
    fn start(test: &str) -> Rig {
        Rig::start_with(test, SONG_LRC)
    }

    fn start_with(test: &str, song: &str) -> Rig {
        let dir = std::env::temp_dir().join(format!("pine-island-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (lrc, log, frames) = (
            dir.join("song.lrc"),
            dir.join("log.txt"),
            dir.join("frames.txt"),
        );
        std::fs::write(&lrc, song).unwrap();
        let island = launch(&[
            "--fake-media",
            "Teardrop|Massive Attack",
            "--fake-duration",
            "200",
            "--fake-lyrics",
            lrc.to_str().unwrap(),
            "--fake-log",
            log.to_str().unwrap(),
            "--frame-log",
            frames.to_str().unwrap(),
        ]);
        let hwnd = wait_for("the Island window to show", || {
            Some(island_window(&island.0)).filter(|h| visible(*h))
        });
        Rig {
            island,
            hwnd,
            log,
            frames,
            dir,
        }
    }

    fn is_island_sized(&self) -> bool {
        let r = window_rect(self.hwnd);
        (r.width, r.height) == (px(420.0), px(33.0))
    }

    fn is_player_sized(&self) -> bool {
        let r = window_rect(self.hwnd);
        (r.width, r.height) == (px(player::WIDTH), px(player::HEIGHT))
    }

    /// Clicks the Island and waits until the Player has finished growing.
    fn open(&self) {
        let r = window_rect(self.hwnd);
        click_at(r.x + r.width / 2, r.y + r.height / 2);
        wait_for("the Player to grow", || {
            self.is_player_sized().then_some(())
        });
        // The clock-based morph ends a frame or two after the last size change.
        std::thread::sleep(Duration::from_millis(150));
    }

    fn wait_closed(&self) {
        wait_for("the Player to shrink back", || {
            self.is_island_sized().then_some(())
        });
    }

    /// What the session was asked to do so far, oldest first.
    fn log(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    /// Each morph so far, as the times (ms) of its frames: from the first frame that is
    /// neither the Island nor the Player through the frame that lands.
    fn morphs(&self) -> Vec<Vec<f64>> {
        let (mut morphs, mut current) = (Vec::new(), Vec::new());
        for line in std::fs::read_to_string(&self.frames).unwrap().lines() {
            let mut fields = line.split(' ');
            let t = fields.next().unwrap().parse::<f64>().unwrap() / 1000.0;
            let morph: f32 = fields.next().unwrap().parse().unwrap();
            if morph > 0.0 && morph < 1.0 {
                current.push(t);
            } else if !current.is_empty() {
                current.push(t);
                morphs.push(std::mem::take(&mut current));
            }
        }
        morphs
    }

    fn expect_log(&self, what: &str, n: usize) {
        wait_for(what, || (self.log().len() >= n).then_some(()));
    }

    fn quit(self) {
        quit(self.island, self.hwnd);
        let _ = std::fs::remove_dir_all(self.dir);
    }
}

#[test]
fn a_click_opens_the_player_and_esc_closes_it_without_taking_the_focus() {
    let _desktop = desktop();
    let rig = Rig::start("esc");
    let other = OtherApp::open(100, 400);
    assert!(rig.is_island_sized());

    rig.open();
    assert_eq!(
        unsafe { GetForegroundWindow() },
        other.hwnd(),
        "opening the Player must not take the focus"
    );
    let r = window_rect(rig.hwnd);
    let (monitor, _) = primary_monitor();
    assert!(
        (r.x * 2 + r.width - (monitor.x * 2 + monitor.width)).abs() <= 1,
        "the Player grows from the Island's centre: {r:?}"
    );
    assert_eq!(r.y, monitor.y + px(5.0), "{r:?}");

    press_escape();
    rig.wait_closed();
    assert_eq!(
        unsafe { GetForegroundWindow() },
        other.hwnd(),
        "the app the user was in still has the focus"
    );
    // The Island opens again, and this time an outside click closes it.
    rig.open();
    let (x, y) = other.centre();
    click_at(x, y);
    rig.wait_closed();
    assert_eq!(unsafe { GetForegroundWindow() }, other.hwnd());
    drop(other);
    rig.quit();
}

#[test]
fn the_seek_bar_lyric_lines_and_controls_reach_the_session() {
    let _desktop = desktop();
    let rig = Rig::start("controls");
    let _other = OtherApp::open(100, 400);
    rig.open();

    // The seek bar: the middle of a 200 s track.
    let bar = (
        player::SEEK_TRACK.x + player::SEEK_TRACK.w / 2.0,
        player::SEEK_HIT.centre().1,
    );
    click_in(rig.hwnd, bar);
    rig.expect_log("the seek", 1);
    let logged = rig.log();
    let sought: f64 = logged[0].strip_prefix("seek ").unwrap().parse().unwrap();
    assert!((sought - 100.0).abs() < 1.5, "{logged:?}");

    // A lyric line: the fake session is now at ~100 s, so the lines are all past. The list
    // is centred on the last one ("Third line") with the earlier ones above it.
    click_in(
        rig.hwnd,
        player::lyric_row(player::CURRENT_ROW - 1).centre(),
    );
    rig.expect_log("the lyric seek", 2);
    assert_eq!(rig.log()[1], "seek 20.000", "{:?}", rig.log());
    // Now at 20 s: "Second line" is current and "First line" is the row above it.
    click_in(
        rig.hwnd,
        player::lyric_row(player::CURRENT_ROW - 1).centre(),
    );
    rig.expect_log("the second lyric seek", 3);
    assert_eq!(rig.log()[2], "seek 10.000", "{:?}", rig.log());

    click_in(rig.hwnd, player::PLAY_PAUSE.centre());
    click_in(rig.hwnd, player::NEXT.centre());
    click_in(rig.hwnd, player::PREVIOUS.centre());
    rig.expect_log("the controls", 6);
    assert_eq!(rig.log()[3..], ["playpause", "next", "previous"]);

    // A click that lands on nothing sends nothing, and the Player stays open.
    click_in(rig.hwnd, (player::WIDTH / 2.0, player::TITLE.y + 1.0));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(rig.log().len(), 6);
    assert!(rig.is_player_sized());
    rig.quit();
}

/// A line far too long for the Player's width in any font, between two short ones.
const LONG_LRC: &str = "[00:00.00]Short opening line\n[01:00.00]Hey now, call it a split, because you know that I do not know how to say it better than this\n[02:00.00]Short closing line\n";

#[test]
fn a_long_lyric_line_wraps_and_a_click_on_its_second_line_seeks_to_it() {
    let _desktop = desktop();
    let rig = Rig::start_with("wrapped", LONG_LRC);
    let _other = OtherApp::open(100, 400);
    rig.open();

    // At the start the short opening line is current, in the middle of the list, and the
    // long one is the row below it: two lines tall, so it ends 16 DIPs lower than a single
    // row would. The list's slots are 5 x 30 DIPs from LYRICS_TOP; the middle row is 30.
    let below_middle = player::lyric_row(player::CURRENT_ROW + 1);
    let second_line = (below_middle.x + 60.0, below_middle.y + 40.0);
    assert!(
        !below_middle.contains(second_line.0, second_line.1),
        "the point is below a single-line row, where the next line used to be"
    );
    click_in(rig.hwnd, second_line);
    rig.expect_log("the seek to the wrapped line", 1);
    assert_eq!(rig.log()[0], "seek 60.000", "{:?}", rig.log());
    rig.quit();
}

#[test]
fn clicks_while_the_player_is_still_growing_press_nothing() {
    let _desktop = desktop();
    let rig = Rig::start("rapid");
    let _other = OtherApp::open(100, 400);
    let r = window_rect(rig.hwnd);
    let centre = (r.x + r.width / 2, r.y + r.height / 2);
    // Three quick clicks on the Island, then wait for it to settle.
    for _ in 0..3 {
        click_at(centre.0, centre.1);
    }
    wait_for("the Player to grow", || rig.is_player_sized().then_some(()));
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        rig.is_player_sized(),
        "three clicks open it once, they do not toggle"
    );
    assert!(
        rig.log().iter().all(|l| l.starts_with("seek")),
        "{:?}",
        rig.log()
    );
    press_escape();
    rig.wait_closed();
    rig.quit();
}

#[test]
fn a_fullscreen_app_closes_the_player_and_the_island_returns_small() {
    let _desktop = desktop();
    let rig = Rig::start("fullscreen");
    rig.open();
    let app = FullscreenApp::open();
    wait_for("the Island to hide", || (!visible(rig.hwnd)).then_some(()));
    drop(app);
    wait_for("the Island to return", || visible(rig.hwnd).then_some(()));
    assert!(rig.is_island_sized(), "{:?}", window_rect(rig.hwnd));
    rig.quit();
}

#[test]
fn esc_with_the_player_closed_leaves_the_island_alone() {
    let _desktop = desktop();
    let rig = Rig::start("esc-closed");
    let _other = OtherApp::open(100, 400);
    // With the Player closed no hook is installed, so Esc is the app's alone. The
    // Island must not react to it, and stays as it was.
    press_escape();
    std::thread::sleep(Duration::from_millis(300));
    assert!(rig.is_island_sized());
    assert!(visible(rig.hwnd));
    rig.quit();
}

#[test]
fn a_session_with_no_length_still_opens_a_player_and_its_seek_bar_is_inert() {
    let _desktop = desktop();
    let island = launch(&["--fake-media", "Teardrop|Massive Attack"]);
    let hwnd = wait_for("the Island window to show", || {
        Some(island_window(&island.0)).filter(|h| visible(*h))
    });
    let _other = OtherApp::open(100, 400);
    let r = window_rect(hwnd);
    click_at(r.x + r.width / 2, r.y + r.height / 2);
    wait_for("the Player to grow", || {
        let r = window_rect(hwnd);
        ((r.width, r.height) == (px(player::WIDTH), px(player::HEIGHT))).then_some(())
    });
    std::thread::sleep(Duration::from_millis(200));
    click_in(
        hwnd,
        (player::SEEK_TRACK.x + 50.0, player::SEEK_HIT.centre().1),
    );
    std::thread::sleep(Duration::from_millis(300));
    let r = window_rect(hwnd);
    assert_eq!((r.width, r.height), (px(player::WIDTH), px(player::HEIGHT)));
    press_escape();
    wait_for("the Player to shrink back", || {
        let r = window_rect(hwnd);
        ((r.width, r.height) == (px(420.0), px(33.0))).then_some(())
    });
    quit(island, hwnd);
}

#[test]
fn the_player_grows_and_shrinks_at_the_display_refresh_not_the_timer_tick() {
    let _desktop = desktop();
    let rig = Rig::start("pacing");
    let _other = OtherApp::open(100, 400);
    rig.open();
    press_escape();
    rig.wait_closed();
    std::thread::sleep(Duration::from_millis(200));

    let morphs = rig.morphs();
    assert_eq!(morphs.len(), 2, "one open and one close: {morphs:?}");
    let mut gaps: Vec<f64> = morphs
        .iter()
        .flat_map(|m| m.windows(2).map(|w| w[1] - w[0]))
        .collect();
    gaps.sort_by(f64::total_cmp);
    let median = gaps[gaps.len() / 2];
    // One frame per refresh. WM_TIMER's 15.6 ms tick gave ~12 frames per morph, 26 ms
    // apart, on any display. The margins are for a slow CI machine.
    let refresh = refresh_period_ms();
    let fewest = (0.75 * player::MORPH.as_secs_f64() * 1000.0 / refresh) as usize;
    for m in &morphs {
        assert!(
            m.len() >= fewest,
            "{} frames in a 280 ms morph, refresh {refresh:.1} ms: {m:?}",
            m.len()
        );
    }
    assert!(
        median <= refresh * 1.25,
        "median frame gap {median:.1} ms, refresh {refresh:.1} ms: {gaps:?}"
    );
    rig.quit();
}

/// The primary display's refresh period as DWM composes it; 60 Hz if DWM will not say.
fn refresh_period_ms() -> f64 {
    use windows::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
    let mut info = DWM_TIMING_INFO {
        cbSize: size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    let rate = unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut info) }
        .ok()
        .filter(|_| info.rateRefresh.uiNumerator > 0 && info.rateRefresh.uiDenominator > 0)
        .map(|_| info.rateRefresh.uiNumerator as f64 / info.rateRefresh.uiDenominator as f64);
    1000.0 / rate.unwrap_or(60.0)
}
