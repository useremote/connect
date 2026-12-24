//! What the remote-connect command and Remote Connect share: the local pipe between them, the names both find each other
//! by, and the installer's change to PATH.
#![cfg(windows)]

pub mod path;
pub mod pipe;

/// The name of this Windows session's one running copy: an event the app holds (src/tray.rs). Debug runs with
/// REMOTE_TEST_DIR use their own.
pub fn instance() -> String {
    let mut name = String::from("Local\\dev.remote.host.open");
    if cfg!(debug_assertions)
        && let Some(dir) = std::env::var_os("REMOTE_TEST_DIR")
    {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        dir.hash(&mut hasher);
        name.push_str(&format!(".test.{:x}", hasher.finish()));
    }
    name
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
