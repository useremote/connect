fn main() {
    // The install channel is compiled in (src/channel.rs).
    println!("cargo:rerun-if-env-changed=REMOTE_CHANNEL");
    tauri_build::build();
}
