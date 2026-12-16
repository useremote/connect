fn main() {
    // What the build is made as: stable, beta, experimental, or development when unset (src/channel.rs).
    println!("cargo:rerun-if-env-changed=REMOTE_BUILD_CHANNEL");
    tauri_build::build();
}
