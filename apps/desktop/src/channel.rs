//! Release channels (packages/update), and the Host's name on each.
pub use remote_update::channel::*;

/// The display name for this build. Installation and data use the same identity on both channels.
pub fn display_name() -> &'static str {
    if build() == Some(Channel::Dev) { "Remote Connect (Dev)" } else { "Remote Connect" }
}
