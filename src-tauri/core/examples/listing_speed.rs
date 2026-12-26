//! How long a folder listing takes in Rust: read + sort (`read_listing`), then the JSON the
//! app sends to the window. Run with the release profile for real numbers:
//!
//! cargo run -p catamaran-core --example listing_speed --release -- C:\Windows\System32 C:\Windows\WinSxS
use catamaran_core::fs_ops::{read_listing, SortBy, SortSpec};
use std::time::Instant;

fn main() {
    let folders: Vec<String> = std::env::args().skip(1).collect();
    for path in folders {
        for round in 1..=3 {
            let t = Instant::now();
            let listing = match read_listing(&path, SortSpec { by: SortBy::Name, desc: false, dirs_by_name: true }) {
                Ok(l) => l,
                Err(e) => {
                    println!("{path}: {e}");
                    break;
                }
            };
            let read = t.elapsed();
            let t0 = Instant::now();
            let _ = read_listing(&path, SortSpec { by: SortBy::None, desc: false, dirs_by_name: true });
            let unsorted = t0.elapsed();
            let t = Instant::now();
            let json = serde_json::to_string(&listing).unwrap();
            let encode = t.elapsed();
            let count = json.matches("\"name\":").count();
            println!(
                "{path} (round {round}): {count} entries, read+sort {:.1} ms (read only {:.1} ms), JSON {:.1} ms, {:.1} MB",
                read.as_secs_f64() * 1e3,
                unsorted.as_secs_f64() * 1e3,
                encode.as_secs_f64() * 1e3,
                json.len() as f64 / 1e6
            );
        }
    }
}
