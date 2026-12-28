//! Stamps the version, from the same two places as the app (../build.rs): tauri.conf.json, with TAURI_CONFIG over it.
fn main() {
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
    println!("cargo:rerun-if-changed=../tauri.conf.json");
    let config: serde_json::Value = serde_json::from_str(&std::fs::read_to_string("../tauri.conf.json").expect("tauri.conf.json")).expect("tauri.conf.json is JSON");
    let stamp: serde_json::Value = std::env::var("TAURI_CONFIG").ok().and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
    let version = stamp["version"].as_str().or(config["version"].as_str()).expect("tauri.conf.json has no version");
    println!("cargo:rustc-env=REMOTE_VERSION={version}");
    println!("cargo:rerun-if-changed=../version.rc");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile_for("../version.rc", ["remote-connect"], version_info(version, "Remote Connect command", "remote-connect.exe")).manifest_optional().expect("version.rc");
    }
}

/// What version.rc says about the program. 1.0.1-dev.289 is 1.0.1.289 in the numbers, which take no text.
fn version_info(version: &str, description: &str, file: &str) -> Vec<String> {
    let (release, build) = version.split_once('-').unwrap_or((version, "0"));
    let build: u16 = build.rsplit('.').next().and_then(|n| n.parse().ok()).unwrap_or(0);
    let text = |name: &str, value: &str| format!("{name}=\"{value}\"");
    vec![
        format!("APP_VERSION_NUMBERS={},{build}", release.replace('.', ",")),
        text("APP_VERSION", version),
        text("APP_DESCRIPTION", description),
        text("APP_PRODUCT", "Remote Connect"),
        text("APP_FILE", file),
    ]
}
