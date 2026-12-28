//! Remote Connect's side of the verified updater it shares with Remote Server (crates/update).
pub use remote_update::{Asset, Installer, TEST_BUILD, Trust};

pub fn clean_stale() {
    remote_update::clean_stale(&remote_update::CONNECT);
}

pub fn verify(repo: &str, release: &super::GitHubRelease, version: &str, trust: &Trust<'_>) -> Result<Installer, String> {
    let tls = crate::tls::client_config().map_err(|_| "Cannot initialize HTTPS.")?;
    let release = remote_update::Release { tag_name: &release.tag_name, html_url: &release.html_url, prerelease: release.prerelease,
        body: release.body.as_deref(), assets: &release.assets };
    remote_update::verify(&remote_update::CONNECT, tls, repo, &release, version, trust)
}
