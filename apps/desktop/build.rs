fn main() {
    // What the build is made as: stable, dev, or development when unset (src/channel.rs).
    println!("cargo:rerun-if-env-changed=REMOTE_BUILD_CHANNEL");
    println!("cargo:rerun-if-env-changed=REMOTE_DASHBOARD_ORIGIN");
    tauri_build::build();
}
