//! Starts a phone share on this PC only (127.0.0.1), to try the phone page in a browser
//! without a phone, a network or the app:
//!
//!   cargo run -p catamaran-core --example phone_share -- <folder> [--uploads]
//!
//! Prints the address, then one line per upload. Runs until it is stopped (Ctrl+C).

use catamaran_core::share::{Share, ShareOptions, UploadHook};
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(folder) = args.iter().find(|a| !a.starts_with("--")) else {
        eprintln!("usage: phone_share <folder> [--uploads]");
        std::process::exit(2);
    };
    let options = ShareOptions {
        folder: PathBuf::from(folder),
        bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port: 0,
        uploads: args.iter().any(|a| a == "--uploads"),
        max_upload: 64 * 1024 * 1024,
        idle: None,
    };
    let hook: UploadHook = Arc::new(|path| println!("uploaded: {}", path.display()));
    match Share::start(options, Some(hook)) {
        Ok(share) => {
            println!("{}", share.url());
            loop {
                std::thread::sleep(Duration::from_secs(5));
                println!("devices: {}", share.devices());
            }
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
