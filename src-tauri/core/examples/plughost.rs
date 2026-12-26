//! The plugin host as a program of its own, for tests/plugins.rs (in Catamaran it is
//! `catamaran.exe --plugin-host`).
fn main() {
    #[cfg(windows)]
    catamaran_core::plugins::host::main();
}
