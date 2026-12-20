//! `cargo run -p island-lyrics --example probe -- "Title" "Artist" <seconds>`: one real
//! lookup against lrclib.net, for checking the TLS path by hand.
use island_core::{LookupRequest, LyricsSource, TrackKey};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let request = LookupRequest {
        key: TrackKey {
            title: a[0].clone(),
            artist: a[1].clone(),
            duration_secs: a[2].parse().unwrap(),
        },
        album: None,
    };
    println!("{:?}", island_lyrics::LrcLib::public().fetch(&request));
}
