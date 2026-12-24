//! Stamps the version, from the same two places as the app (../build.rs): tauri.conf.json, with TAURI_CONFIG over it.
fn main() {
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
    println!("cargo:rerun-if-changed=../tauri.conf.json");
    let config: serde_json::Value = serde_json::from_str(&std::fs::read_to_string("../tauri.conf.json").expect("tauri.conf.json")).expect("tauri.conf.json is JSON");
    let stamp: serde_json::Value = std::env::var("TAURI_CONFIG").ok().and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
    let version = stamp["version"].as_str().or(config["version"].as_str()).expect("tauri.conf.json has no version");
    println!("cargo:rustc-env=REMOTE_VERSION={version}");
}
