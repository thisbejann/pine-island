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
        assert_eq!(actual.y, monitor.y + px(10.0), "{actual:?}");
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
