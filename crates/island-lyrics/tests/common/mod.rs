//! A real Island core wired to the real lyrics adapter (LRCLIB client + disk cache),
//! talking to a local stub that mimics LRCLIB. Time is a fake clock; the "UI thread"
//! is the test, pumping the Island and running its commands.
#![allow(dead_code)]

use island_core::*;
use island_lyrics::{Cached, Limits, LrcLib, Worker};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---------- the stub LRCLIB ----------

#[derive(Clone, Debug)]
pub struct Req {
    pub path: String,
    pub query: HashMap<String, String>,
    pub user_agent: String,
}

pub enum Reply {
    Json(u16, String),
    /// Sends the body a few bytes at a time, `every` apart.
    Drip(String, Duration),
    /// Waits, then answers with the inner reply.
    After(Duration, Box<Reply>),
    /// Accepts the connection and never answers.
    Hang,
    /// Accepts the connection and drops it.
    Close,
}

type Handler = dyn Fn(&Req) -> Reply + Send + Sync;

pub struct Stub {
    pub url: String,
    log: Arc<Mutex<Vec<Req>>>,
    stop: Arc<AtomicBool>,
}

impl Stub {
    pub fn start(handler: impl Fn(&Req) -> Reply + Send + Sync + 'static) -> Stub {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let handler: Arc<Handler> = Arc::new(handler);
        let (l, s) = (log.clone(), stop.clone());
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                if s.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(conn) = conn else { continue };
                let (handler, log, stop) = (handler.clone(), l.clone(), s.clone());
                std::thread::spawn(move || serve(conn, &*handler, &log, &stop));
            }
        });
        Stub { url, log, stop }
    }

    pub fn requests(&self) -> Vec<Req> {
        self.log.lock().unwrap().clone()
    }

    pub fn count(&self) -> usize {
        self.log.lock().unwrap().len()
    }

    pub fn paths(&self) -> Vec<String> {
        self.requests().into_iter().map(|r| r.path).collect()
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the accept loop so it can exit.
        let _ = TcpStream::connect(self.url.trim_start_matches("http://"));
    }
}

fn serve(mut conn: TcpStream, handler: &Handler, log: &Mutex<Vec<Req>>, stop: &AtomicBool) {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        match conn.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            _ => return,
        }
        if head.len() > 16384 {
            return;
        }
    }
    let text = String::from_utf8_lossy(&head).to_string();
    let target = text.split_whitespace().nth(1).unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let user_agent = text
        .lines()
        .find(|l| l.to_lowercase().starts_with("user-agent:"))
        .map(|l| l[11..].trim().to_string())
        .unwrap_or_default();
    let req = Req {
        path: path.into(),
        query: query
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|p| {
                let (k, v) = p.split_once('=').unwrap_or((p, ""));
                (decode(k), decode(v))
            })
            .collect(),
        user_agent,
    };
    log.lock().unwrap().push(req.clone());
    respond(&mut conn, handler(&req), stop);
}

fn respond(conn: &mut TcpStream, reply: Reply, stop: &AtomicBool) {
    match reply {
        Reply::Json(status, body) => {
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = conn.write_all(head.as_bytes());
            let _ = conn.write_all(body.as_bytes());
        }
        Reply::Drip(body, every) => {
            let head = format!(
                "HTTP/1.1 200 X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = conn.write_all(head.as_bytes());
            for chunk in body.as_bytes().chunks(8) {
                if conn.write_all(chunk).is_err() || stop.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(every);
            }
        }
        Reply::After(wait, inner) => {
            std::thread::sleep(wait);
            respond(conn, *inner, stop);
        }
        Reply::Hang => {
            let end = Instant::now() + Duration::from_secs(20);
            while Instant::now() < end && !stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        Reply::Close => {}
    }
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                let h = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("");
                out.push(u8::from_str_radix(h, 16).unwrap_or(b'?'));
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

/// One LRCLIB record as JSON, with an id no other record shares.
pub fn record(name: &str, artist: &str, duration: f64, synced: Option<&str>) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1_000_000);
    record_id(
        NEXT.fetch_add(1, Ordering::SeqCst),
        name,
        artist,
        duration,
        synced,
    )
}

/// One LRCLIB record as JSON, with the given id: the same id is the same record.
pub fn record_id(id: u64, name: &str, artist: &str, duration: f64, synced: Option<&str>) -> String {
    serde_json::json!({
        "id": id, "trackName": name, "artistName": artist, "albumName": "Album",
        "duration": duration, "instrumental": false,
        "plainLyrics": "words", "syncedLyrics": synced,
    })
    .to_string()
}

pub fn ok(body: String) -> Reply {
    Reply::Json(200, body)
}

pub fn not_found() -> Reply {
    Reply::Json(
        404,
        r#"{"code":404,"name":"NotFoundError","message":"Failed to find specified track"}"#.into(),
    )
}

/// Lyrics for a 200 s song: 10 s, 20 s, 30 s.
pub const LRC: &str = "[00:10.00]First line\n[00:20.00]Second line\n[00:30.00]Third line\n";

// ---------- fake time and a temp dir ----------

#[derive(Default)]
pub struct FakeClock(AtomicU64);

impl FakeClock {
    pub fn advance(&self, by: Duration) {
        self.0.fetch_add(by.as_millis() as u64, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        Duration::from_millis(self.0.load(Ordering::SeqCst))
    }
}

pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new() -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "pine-island-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ---------- the rig ----------

/// Notes every finished fetch, so tests can wait for the newest lookup's answer.
struct Recording<S>(S, Arc<Mutex<Vec<TrackKey>>>);

impl<S: LyricsSource> LyricsSource for Recording<S> {
    fn fetch(&self, request: &LookupRequest) -> LyricsOutcome {
        let outcome = self.0.fetch(request);
        self.1.lock().unwrap().push(request.key.clone());
        outcome
    }
}

pub struct Rig {
    pub island: Island,
    pub clock: Arc<FakeClock>,
    /// Wall-clock seconds the cache sees.
    pub wall: Arc<AtomicU64>,
    feed: Feed,
    wakes: Arc<AtomicUsize>,
    pushed: usize,
    newest: Option<TrackKey>,
    finished: Arc<Mutex<Vec<TrackKey>>>,
    worker: Worker,
}

pub fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

pub fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

pub fn quick_limits() -> Limits {
    Limits {
        request_timeout: Duration::from_millis(1500),
        connect_timeout: Duration::from_millis(800),
        ..Limits::default()
    }
}

impl Rig {
    pub fn new(base_url: &str, cache: PathBuf) -> Rig {
        Self::with_limits(base_url, cache, quick_limits())
    }

    pub fn with_limits(base_url: &str, cache: PathBuf, limits: Limits) -> Rig {
        let wall = Arc::new(AtomicU64::new(1_800_000_000));
        let w = wall.clone();
        let source = Cached::with_clock(
            LrcLib::new(base_url, "pine-island/test", limits),
            cache,
            Arc::new(move || w.load(Ordering::SeqCst)),
        );
        let finished = Arc::new(Mutex::new(Vec::new()));
        let source = Recording(source, finished.clone());
        let wakes = Arc::new(AtomicUsize::new(0));
        let n = wakes.clone();
        let feed = Feed::new(move || {
            n.fetch_add(1, Ordering::SeqCst);
        });
        let clock = Arc::new(FakeClock::default());
        Rig {
            island: Island::with_clock(clock.clone()),
            clock,
            wall,
            worker: Worker::new(Arc::new(source), feed.clone()),
            feed,
            wakes,
            pushed: 0,
            newest: None,
            finished,
        }
    }

    fn push(&mut self, event: Event) {
        self.pushed += 1;
        self.feed.push(event);
    }

    fn id() -> SessionId {
        SessionId("chrome".into())
    }

    /// The media adapter reports a track starting at `position`.
    pub fn start(
        &mut self,
        title: &str,
        artist: &str,
        album: Option<&str>,
        seconds: f64,
        position: Duration,
    ) {
        self.push(Event::SessionChanged(Some(Self::id())));
        self.push(Event::Properties {
            session: Self::id(),
            title: Some(title.into()),
            artist: Some(artist.into()),
            album: album.map(Into::into),
            cover: None,
        });
        self.timeline(position, Some(seconds), 1.0);
        self.state(Playback::Playing);
    }

    pub fn timeline(&mut self, position: Duration, seconds: Option<f64>, rate: f64) {
        self.push(Event::Timeline {
            session: Self::id(),
            position,
            stamped_ago: None,
            duration: seconds.map(Duration::from_secs_f64),
            rate,
        });
    }

    /// A timeline report the way the media adapter sends it: stamped `stamped_ago`
    /// seconds before it arrives.
    pub fn report(
        &mut self,
        position: Duration,
        stamped_ago: Option<f64>,
        seconds: f64,
        rate: f64,
    ) {
        self.push(Event::Timeline {
            session: Self::id(),
            position,
            stamped_ago,
            duration: Some(Duration::from_secs_f64(seconds)),
            rate,
        });
    }

    pub fn state(&mut self, state: Playback) {
        self.push(Event::Playback {
            session: Self::id(),
            state,
        });
    }

    pub fn end_session(&mut self) {
        self.push(Event::SessionChanged(None));
    }

    /// One UI-thread turn: pump the feed and run what the Island asked for.
    pub fn pump(&mut self) -> Vec<Command> {
        let commands = self.island.pump(&self.feed);
        self.run(&commands);
        commands
    }

    pub fn tick(&mut self) -> Vec<Command> {
        let commands = self.island.tick();
        self.run(&commands);
        commands
    }

    fn run(&mut self, commands: &[Command]) {
        for c in commands {
            if let Command::Lookup(request) = c {
                self.newest = Some(request.key.clone());
                self.worker.lookup(request.clone());
            }
        }
    }

    /// Pumps until the newest lookup has finished (older ones are dropped or ignored)
    /// or `limit` passes, and returns how long that took.
    pub fn settle(&mut self, limit: Duration) -> Duration {
        let start = Instant::now();
        self.pump();
        if let Some(key) = self.newest.clone() {
            while !self.finished.lock().unwrap().contains(&key) && start.elapsed() < limit {
                std::thread::sleep(Duration::from_millis(5));
            }
            // The answer is pushed just after the fetch is noted.
            std::thread::sleep(Duration::from_millis(30));
        }
        self.pump();
        start.elapsed()
    }

    pub fn text(&self) -> &str {
        &self.island.view().text
    }

    pub fn lyric(&self) -> bool {
        self.island.view().synced
    }
}
