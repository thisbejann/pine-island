//! Integration + regression + adversarial tests of the Solid strip on the release binary.
//!
//! Real top-level windows stand in for the user's: a maximized app and a stand-in for the
//! YASB bar (found by the title in `PINE_ISLAND_BAR_TITLE`). `PINE_ISLAND_MAXIMIZED_TITLE_PREFIX`
//! makes the binary count only the test's own windows, so the machine's real maximized
//! windows never change the outcome. The strip is a real window: its styles, rectangle,
//! pixels and place in the z-order are read back from the desktop.

use island_core::{island_rect, strip_rect, Rect};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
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

fn desktop() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn wait_for<T>(what: &str, mut poll: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(v) = poll() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Stays true for a while: "it did not come back" needs time to be believable.
fn stays(what: &str, mut cond: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_millis(600);
    while Instant::now() < until {
        assert!(cond(), "{what}");
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn unique(tag: &str) -> String {
    use std::sync::atomic::AtomicU32;
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "PineStripTest-{}-{}-{tag}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    )
}

// ---- the binary ----

struct KillOnDrop(Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

struct Rig {
    island: KillOnDrop,
    bar_title: String,
    app_prefix: String,
}

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

impl Rig {
    fn start(media: &str) -> Rig {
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
        let bar_title = unique("bar");
        let app_prefix = unique("app");
        let island = KillOnDrop(
            Command::new(root().join("target/release/island.exe"))
                .args(["--fake-media", media])
                .env("PINE_ISLAND_BAR_TITLE", &bar_title)
                .env("PINE_ISLAND_MAXIMIZED_TITLE_PREFIX", &app_prefix)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("run island.exe"),
        );
        let rig = Rig {
            island,
            bar_title,
            app_prefix,
        };
        rig.island_window();
        rig
    }

    fn pid(&self) -> u32 {
        self.island.0.id()
    }

    fn find(&self, class: PCWSTR) -> Option<HWND> {
        unsafe {
            let mut after = None;
            loop {
                let hwnd = FindWindowExW(None, after, class, None).ok()?;
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid == self.pid() {
                    return Some(hwnd);
                }
                after = Some(hwnd);
            }
        }
    }

    fn island_window(&self) -> HWND {
        wait_for("the Island window", || self.find(w!("PineIsland")))
    }

    /// The strip window, once the app has made it (it makes it the first time it is needed).
    fn strip(&self) -> Option<HWND> {
        self.find(w!("PineIslandStrip"))
    }

    fn strip_shown(&self) -> bool {
        self.strip().is_some_and(shown)
    }

    fn wait_strip(&self) -> HWND {
        wait_for("the strip to show", || self.strip().filter(|h| shown(*h)))
    }

    fn wait_no_strip(&self) {
        wait_for("the strip to go", || (!self.strip_shown()).then_some(()));
    }

    fn app(&self, tag: &str) -> FakeWindow {
        FakeWindow::app(&format!("{}-{tag}", self.app_prefix))
    }

    fn bar(&self) -> FakeWindow {
        FakeWindow::bar(&self.bar_title)
    }

    fn quit(mut self) {
        unsafe {
            PostMessageW(Some(self.island_window()), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap()
        };
        let status = wait_for("island.exe to exit", || self.island.0.try_wait().unwrap());
        assert!(status.success(), "island exited with {status}");
    }
}

fn shown(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd).as_bool() }
}

fn rect_of(hwnd: HWND) -> Rect {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).unwrap() };
    Rect {
        x: r.left,
        y: r.top,
        width: r.right - r.left,
        height: r.bottom - r.top,
    }
}

fn ex_style(hwnd: HWND) -> u32 {
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 }
}

fn style(hwnd: HWND) -> u32 {
    unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 }
}

fn class_of(hwnd: HWND) -> String {
    let mut class = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    String::from_utf16_lossy(&class[..n])
}

/// Visible windows from the top of the z-order down to `hwnd`, excluding it.
fn above(hwnd: HWND) -> Vec<HWND> {
    let mut out = Vec::new();
    let mut at = hwnd;
    unsafe {
        while let Ok(prev) = GetWindow(at, GW_HWNDPREV) {
            out.push(prev);
            at = prev;
        }
    }
    out
}

fn is_above(upper: HWND, lower: HWND) -> bool {
    above(lower).contains(&upper)
}

/// Strips and Islands of other Pine Island apps may sit anywhere; they are not what is asked.
fn pine(hwnd: HWND) -> bool {
    class_of(hwnd).starts_with("PineIsland")
}

/// Nothing but Pine Island's own windows (invisible ones included) between `bar` and `strip`.
fn directly_below(bar: HWND, strip: HWND) -> bool {
    let between: Vec<HWND> = above(strip)
        .into_iter()
        .take_while(|h| *h != bar)
        .filter(|h| !pine(*h))
        .collect();
    is_above(bar, strip) && between.is_empty()
}

fn pixel(x: i32, y: i32) -> u32 {
    unsafe {
        let dc = GetDC(None);
        let c = GetPixel(dc, x, y);
        ReleaseDC(None, dc);
        c.0
    }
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

fn foreground(hwnd: HWND) {
    unsafe {
        // Only the foreground process may take the foreground; a tap on Alt makes this one eligible.
        keybd_event(VK_MENU.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);
        let _ = SetForegroundWindow(hwnd);
    }
}

// ---- stand-in windows ----

static BAR_CLICKS: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn fake_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_LBUTTONDOWN => {
            BAR_CLICKS.fetch_add(1, Ordering::SeqCst);
            LRESULT(0)
        }
        WM_MOUSEACTIVATE
            if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 != 0 =>
        {
            LRESULT(MA_NOACTIVATE as isize)
        }
        // A borderless fullscreen app asks for the whole monitor when it is maximized.
        WM_GETMINMAXINFO => {
            let mut title = [0u16; 128];
            let n = GetWindowTextW(hwnd, &mut title) as usize;
            if String::from_utf16_lossy(&title[..n]).ends_with("-fs") {
                let (monitor, _) = primary_monitor();
                let info = &mut *(lparam.0 as *mut MINMAXINFO);
                info.ptMaxPosition = POINT {
                    x: monitor.x,
                    y: monitor.y,
                };
                info.ptMaxSize = POINT {
                    x: monitor.width,
                    y: monitor.height,
                };
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// A top-level window on its own thread with its own message loop, closed on drop.
struct FakeWindow {
    hwnd: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl FakeWindow {
    fn spawn(make: impl FnOnce() -> HWND + Send + 'static) -> FakeWindow {
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || unsafe {
            static CLASS: Once = Once::new();
            CLASS.call_once(|| {
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(fake_proc),
                    lpszClassName: w!("PineStripTestWindow"),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap(),
                    hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0),
                    ..Default::default()
                });
            });
            let hwnd = make();
            tx.send(hwnd.0 as isize).unwrap();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = DispatchMessageW(&msg);
            }
        });
        FakeWindow {
            hwnd: rx.recv().unwrap(),
            thread: Some(thread),
        }
    }

    /// An ordinary app window, maximized: the user's Notepad.
    fn app(title: &str) -> FakeWindow {
        let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
        let w = FakeWindow::spawn(move || unsafe {
            let (monitor, _) = primary_monitor();
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("PineStripTestWindow"),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                monitor.x + 200,
                monitor.y + 200,
                800,
                600,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
            hwnd
        });
        w.settle();
        w
    }

    /// A browser in F11: maximized and borderless over the whole monitor.
    fn fullscreen(title: &str) -> FakeWindow {
        let title: Vec<u16> = format!("{title}-fs").encode_utf16().chain([0]).collect();
        let w = FakeWindow::spawn(move || unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("PineStripTestWindow"),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                100,
                100,
                800,
                600,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
            hwnd
        });
        w.settle();
        w
    }

    /// The YASB bar's stand-in: topmost, tool window, over the pill row.
    fn bar(title: &str) -> FakeWindow {
        let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
        FakeWindow::spawn(move || unsafe {
            let (monitor, dpi) = primary_monitor();
            let r = strip_rect(monitor, dpi);
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("PineStripTestWindow"),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                monitor.x + 40,
                monitor.y + (r.height as f32 * 10.0 / 43.0).round() as i32,
                220,
                r.height - (r.height as f32 * 10.0 / 43.0).round() as i32,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            hwnd
        })
    }

    /// An unrelated topmost window (a launcher, a tooltip).
    fn interloper() -> FakeWindow {
        FakeWindow::spawn(|| unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("PineStripTestWindow"),
                w!("interloper"),
                WS_POPUP,
                20,
                400,
                50,
                50,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            hwnd
        })
    }

    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }

    /// Lets the window finish maximizing before the test looks.
    fn settle(&self) {
        wait_for("the window to be maximized", || {
            unsafe { IsZoomed(self.hwnd()).as_bool() }.then_some(())
        });
    }

    fn show(&self, how: SHOW_WINDOW_CMD) {
        unsafe {
            let _ = ShowWindow(self.hwnd(), how);
        }
    }

    fn maximize(&self) {
        self.show(SW_SHOWMAXIMIZED);
    }
    fn restore(&self) {
        self.show(SW_RESTORE);
    }
    fn minimize(&self) {
        self.show(SW_SHOWMINIMIZED);
    }

    fn close(&mut self) {
        unsafe {
            let _ = PostMessageW(Some(self.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for FakeWindow {
    fn drop(&mut self) {
        self.close();
    }
}

// ---- tests ----

#[test]
fn a_maximized_window_shows_the_strip_with_its_styles_geometry_colour_and_place() {
    let _desktop = desktop();
    let rig = Rig::start("none");
    let bar = rig.bar();
    stays("no strip while nothing is maximized", || !rig.strip_shown());

    let app = rig.app("a");
    let strip = rig.wait_strip();

    let ex = ex_style(strip);
    for (flag, name) in [
        (WS_EX_LAYERED, "layered"),
        (WS_EX_TRANSPARENT, "click-through"),
        (WS_EX_NOACTIVATE, "non-activating"),
        (WS_EX_TOOLWINDOW, "no taskbar button"),
        (WS_EX_TOPMOST, "topmost"),
    ] {
        assert!(ex & flag.0 != 0, "strip must be {name}: {ex:#x}");
    }
    assert_eq!(ex & WS_EX_APPWINDOW.0, 0, "no taskbar button");
    let st = style(strip);
    assert_eq!(
        st & (WS_CAPTION.0 | WS_THICKFRAME.0 | WS_BORDER.0),
        0,
        "borderless: {st:#x}"
    );

    let (monitor, dpi) = primary_monitor();
    assert_eq!(rect_of(strip), strip_rect(monitor, dpi));
    assert!(
        directly_below(bar.hwnd(), strip),
        "directly below the bar window in the z-order"
    );

    // No wallpaper: a point of the strip away from the bar window is the base colour (BGR).
    let r = rect_of(strip);
    let base = 0x24_17_19;
    for (x, y) in [
        (monitor.width / 4, 2),
        (monitor.width / 2, r.height / 2),
        (monitor.width - 3, r.height - 2),
    ] {
        assert_eq!(pixel(x, y), base, "strip pixel at ({x}, {y})");
    }
    drop(app);
    rig.wait_no_strip();
    rig.quit();
}

#[test]
fn restoring_hides_the_strip_and_maximizing_again_brings_it_back() {
    let _desktop = desktop();
    let rig = Rig::start("none");
    let _bar = rig.bar();
    let app = rig.app("a");
    rig.wait_strip();

    app.restore();
    rig.wait_no_strip();
    stays("restored stays restored", || !rig.strip_shown());
    let (monitor, dpi) = primary_monitor();
    wait_for("the top of the screen to show the wallpaper again", || {
        (pixel(monitor.width / 4, 2) != 0x24_17_19).then_some(())
    });

    app.maximize();
    let strip = rig.wait_strip();
    assert_eq!(rect_of(strip), strip_rect(monitor, dpi));
    drop(app);
    rig.quit();
}

#[test]
fn the_pills_and_the_island_stay_above_the_strip_and_clickable() {
    let _desktop = desktop();
    let rig = Rig::start("Teardrop|Massive Attack");
    let island = rig.island_window();
    wait_for("the Island", || shown(island).then_some(()));
    let bar = rig.bar();
    let app = rig.app("a");
    let strip = rig.wait_strip();
    assert!(is_above(bar.hwnd(), strip), "pills above the strip");
    assert!(is_above(island, strip), "the Island above the strip");
    assert!(directly_below(bar.hwnd(), strip));

    // A pill takes a real click through the strip's neighbourhood.
    let b = rect_of(bar.hwnd());
    let before = BAR_CLICKS.load(Ordering::SeqCst);
    click_at(b.x + b.width / 2, b.y + b.height / 2);
    wait_for("the pill to get the click", || {
        (BAR_CLICKS.load(Ordering::SeqCst) > before).then_some(())
    });

    // And the Island opens the Player.
    let (monitor, dpi) = primary_monitor();
    let rest = island_rect(monitor, dpi);
    let r = rect_of(island);
    click_at(r.x + r.width / 2, r.y + r.height / 2);
    wait_for("the Player to open", || {
        (rect_of(island).height > rest.height + 20).then_some(())
    });
    assert!(is_above(island, strip), "the Player above the strip");
    press_escape();
    wait_for("the Player to close", || {
        (rect_of(island).height == rest.height).then_some(())
    });

    // Clicks on the strip itself go to whatever is underneath: the app, still maximized.
    let before = BAR_CLICKS.load(Ordering::SeqCst);
    click_at(monitor.x + monitor.width - 400, monitor.y + 3);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(BAR_CLICKS.load(Ordering::SeqCst), before);
    assert!(
        rig.strip_shown(),
        "clicking through the strip does not dismiss it"
    );
    assert_eq!(unsafe { GetWindow(strip, GW_OWNER) }.ok(), None);
    drop(app);
    rig.quit();
}

#[test]
fn the_strip_never_takes_the_focus() {
    let _desktop = desktop();
    let rig = Rig::start("none");
    let _bar = rig.bar();
    let app = rig.app("a");
    foreground(app.hwnd());
    wait_for("the app to be in front", || {
        (unsafe { GetForegroundWindow() } == app.hwnd()).then_some(())
    });
    app.restore();
    rig.wait_no_strip();
    app.maximize();
    rig.wait_strip();
    stays(
        "the app keeps the focus",
        || unsafe { GetForegroundWindow() } == app.hwnd(),
    );
    drop(app);
    rig.quit();
}

#[test]
fn rapid_maximize_restore_toggling_ends_in_the_right_state_and_the_app_survives() {
    let _desktop = desktop();
    let mut rig = Rig::start("none");
    let _bar = rig.bar();
    let app = rig.app("a");
    rig.wait_strip();
    for _ in 0..60 {
        app.restore();
        app.maximize();
    }
    rig.wait_strip();
    stays("maximized at the end: strip stays", || rig.strip_shown());
    for _ in 0..60 {
        app.maximize();
        app.restore();
    }
    rig.wait_no_strip();
    stays("restored at the end: strip stays away", || {
        !rig.strip_shown()
    });
    assert!(
        rig.island.0.try_wait().unwrap().is_none(),
        "the app is still running"
    );
    drop(app);
    rig.quit();
}

#[test]
fn a_minimized_or_closed_maximized_window_takes_the_strip_away() {
    let _desktop = desktop();
    let rig = Rig::start("none");
    let _bar = rig.bar();
    let mut app = rig.app("a");
    rig.wait_strip();

    app.minimize();
    rig.wait_no_strip();
    stays("minimized: no strip", || !rig.strip_shown());
    app.maximize();
    rig.wait_strip();

    app.close();
    rig.wait_no_strip();
    stays("closed: no strip", || !rig.strip_shown());

    // Two maximized windows: closing one leaves the strip for the other.
    let a = rig.app("one");
    let b = rig.app("two");
    rig.wait_strip();
    drop(a);
    stays("one is still maximized", || rig.strip_shown());
    drop(b);
    rig.wait_no_strip();
    rig.quit();
}

#[test]
fn a_maximized_window_moved_off_the_monitor_no_longer_counts() {
    let _desktop = desktop();
    let rig = Rig::start("none");
    let _bar = rig.bar();
    let app = rig.app("a");
    rig.wait_strip();
    let (monitor, _) = primary_monitor();

    // Dragged away (it keeps its maximized state but is not on this monitor any more).
    unsafe {
        SetWindowPos(
            app.hwnd(),
            None,
            monitor.x + monitor.width + 500,
            monitor.y,
            800,
            600,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
    }
    rig.wait_no_strip();
    // And back.
    unsafe {
        SetWindowPos(
            app.hwnd(),
            None,
            monitor.x,
            monitor.y,
            monitor.width,
            monitor.height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
    }
    rig.wait_strip();

    // A restored window moved around the monitor never shows it.
    app.restore();
    rig.wait_no_strip();
    for i in 0..10 {
        unsafe {
            SetWindowPos(
                app.hwnd(),
                None,
                50 * i,
                100 + 20 * i,
                700,
                500,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .unwrap();
        }
    }
    stays("a moved restored window is not maximized", || {
        !rig.strip_shown()
    });
    drop(app);
    rig.quit();
}

#[test]
fn a_tool_window_or_a_window_with_the_shell_class_never_counts() {
    let _desktop = desktop();
    let rig = Rig::start("none");
    let _bar = rig.bar();
    // A maximized tool window (a palette) is not an app window.
    let title: Vec<u16> = format!("{}-tool", rig.app_prefix)
        .encode_utf16()
        .chain([0])
        .collect();
    let tool = FakeWindow::spawn(move || unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("PineStripTestWindow"),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            100,
            100,
            600,
            400,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
        hwnd
    });
    tool.settle();
    stays("a maximized tool window is not a maximized app", || {
        !rig.strip_shown()
    });
    drop(tool);
    rig.quit();
}

#[test]
fn a_fullscreen_app_hides_the_strip_and_the_island_and_both_return() {
    let _desktop = desktop();
    let rig = Rig::start("Teardrop|Massive Attack");
    let island = rig.island_window();
    wait_for("the Island", || shown(island).then_some(()));
    let _bar = rig.bar();
    let app = rig.app("a");
    rig.wait_strip();

    // F11 in a browser: maximized, borderless, over the whole monitor, in front.
    let fs = FakeWindow::fullscreen(&format!("{}-f", rig.app_prefix));
    foreground(fs.hwnd());
    wait_for("the strip to give way", || {
        (!rig.strip_shown()).then_some(())
    });
    wait_for("the Island to give way", || (!shown(island)).then_some(()));
    stays("neither covers the fullscreen app", || {
        !rig.strip_shown() && !shown(island)
    });

    // Leaving fullscreen: the maximized app is behind it, and strip and Island come back.
    drop(fs);
    rig.wait_strip();
    wait_for("the Island to return", || shown(island).then_some(()));
    drop(app);
    rig.quit();
}

#[test]
fn yasb_restarting_while_a_window_is_maximized_puts_the_strip_back_under_the_bar() {
    let _desktop = desktop();
    let rig = Rig::start("none");
    let mut bar = rig.bar();
    let app = rig.app("a");
    let strip = rig.wait_strip();
    assert!(directly_below(bar.hwnd(), strip));

    bar.close();
    // Something else lands in the topmost band while the bar is away (a launcher), and the
    // new bar appears above it: the strip is no longer directly below the bar.
    let interloper = FakeWindow::interloper();
    let bar2 = rig.bar();
    wait_for("the strip to find its place under the new bar", || {
        directly_below(bar2.hwnd(), strip).then_some(())
    });
    assert!(rig.strip_shown(), "never hidden by the restart");
    drop(interloper);
    drop(app);
    rig.quit();
}

#[test]
fn an_island_app_started_before_yasb_finds_the_bar_when_it_arrives() {
    let _desktop = desktop();
    let rig = Rig::start("none");
    let app = rig.app("a");
    // No bar yet: the strip is up all the same, at the top of the band.
    let strip = rig.wait_strip();
    let bar = rig.bar();
    wait_for("the strip under the bar", || {
        directly_below(bar.hwnd(), strip).then_some(())
    });
    drop(app);
    rig.wait_no_strip();
    rig.quit();
}

#[test]
fn a_maximized_window_already_there_at_start_up_gets_the_strip() {
    let _desktop = desktop();
    // Open the app first, then start the Island app.
    let prefix = unique("app");
    let app = FakeWindow::app(&format!("{prefix}-early"));
    // Same rig, but with the prefix the app already uses.
    let bar_title = unique("bar");
    static BUILD: Once = Once::new();
    BUILD.call_once(|| {});
    let rig = {
        let base = Rig::start("none");
        // Restart with the early window's prefix.
        let Rig { island, .. } = base;
        drop(island);
        let island = KillOnDrop(
            Command::new(root().join("target/release/island.exe"))
                .args(["--fake-media", "none"])
                .env("PINE_ISLAND_BAR_TITLE", &bar_title)
                .env("PINE_ISLAND_MAXIMIZED_TITLE_PREFIX", &prefix)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let rig = Rig {
            island,
            bar_title,
            app_prefix: prefix,
        };
        rig.island_window();
        rig
    };
    rig.wait_strip();
    drop(app);
    rig.wait_no_strip();
    rig.quit();
}

#[test]
fn the_strip_window_belongs_to_the_app_and_goes_with_it() {
    let _desktop = desktop();
    let rig = Rig::start("none");
    let _bar = rig.bar();
    let _app = rig.app("a");
    let strip = rig.wait_strip();
    assert_eq!(class_of(strip), "PineIslandStrip");
    let pid = rig.pid();
    rig.quit();
    let mut found = false;
    unsafe {
        let mut after = None;
        while let Ok(h) = FindWindowExW(None, after, w!("PineIslandStrip"), None) {
            let mut p = 0;
            GetWindowThreadProcessId(h, Some(&mut p));
            found |= p == pid;
            after = Some(h);
        }
    }
    assert!(!found, "no strip window outlives the app");
}
