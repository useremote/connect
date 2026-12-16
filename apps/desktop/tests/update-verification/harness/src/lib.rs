//! The host app's update verifier (apps/desktop/src/updates.rs, unchanged) built on its own. `reqwest` here is
//! ../fake-reqwest, so `verify` and `Installer::download` run their real code against fixture bytes and never reach
//! the network. updates.rs's own unit tests run here too.

/// Mirrors `GitHubRelease` in apps/desktop/src/main.rs (the fields serde reads from GitHub's release list).
/// updates.rs reaches it as `super::GitHubRelease`.
#[derive(serde::Deserialize)]
#[allow(dead_code)]
pub struct GitHubRelease {
    #[serde(default)]
    assets: Vec<updates::Asset>,
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: String,
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

#[path = "../../../../src/channel.rs"]
#[allow(dead_code)]
pub mod channel;

#[path = "../../../../src/updates.rs"]
#[allow(dead_code)]
pub mod updates;

/// Stands in for src/tls.rs: fake-reqwest makes no connections, so it needs no TLS configuration.
pub mod tls {
    pub fn client_config() -> Result<std::sync::Arc<()>, String> {
        Ok(std::sync::Arc::new(()))
    }
}

#[cfg(test)]
mod fixtures;
