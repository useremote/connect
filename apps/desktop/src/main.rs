#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Remote host app. The window is drawn by the Kumo frontend in `ui/`; this side owns state.
//!
mod bridge;
mod credstore;
use bridge::Bridge;

use std::{fs, path::PathBuf, sync::{Arc, Mutex}};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

/// The icon set the dashboard offers, in the same order.
const DEVICE_TYPES: [&str; 10] = [
    "desktop", "laptop", "server", "mini-pc", "monitor", "tv", "console", "tablet", "phone", "vm",
];
/// Long enough for a descriptive name, short enough for the header and the dashboard list (which accepts up to 60).
const NAME_LIMIT: usize = 32;

/// How this computer appears in the dashboard. Saved as `device.json` in the app's config folder.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Device {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    /// False until the dashboard has the latest name and icon. Pairing will send them.
    synced: bool,
}

/// The dashboard this computer pairs with. Saved as `connection.json` beside `device.json`.
/// The device credential is not here: Windows Credential Manager keeps it (credstore.rs).
#[derive(Clone, Serialize, Deserialize)]
struct Connection {
    origin: String,
}

struct Host {
    bridge: Mutex<Option<Arc<Bridge>>>,
    connection: Mutex<Option<Connection>>,
    device: Mutex<Device>,
    file: Option<PathBuf>,
    /** Release pages from the last update check. Only these can be opened in the browser. */
    release_urls: Mutex<Vec<String>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    device: Device,
    /// The name Windows uses, which Restore in the edit dialog puts back.
    system_name: String,
    running: bool,
    #[serde(flatten)]
    link: bridge::LinkState,
    /// The dashboard origin, or None until one is set or found.
    dashboard: Option<String>,
    /// True when REMOTE_ORIGIN sets the dashboard, so the app cannot change it.
    dashboard_fixed: bool,
}

/// A dashboard address set for one run (REMOTE_ORIGIN). It replaces the saved one and cannot be changed in the app.
fn fixed_origin() -> Option<String> {
    std::env::var("REMOTE_ORIGIN").ok().and_then(|o| normalize(&o).ok())
}

fn normalize(address: &str) -> Result<String, String> {
    bridge::endpoint(address, "/api/host")?;
    Ok(bridge::pin_loopback(address)?.origin().ascii_serialization())
}

/// A dashboard running on this computer, offered for the person to confirm. Never used without that:
/// any local program could answer on this port.
async fn find_local() -> Option<String> {
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_millis(800)).build().ok()?;
    let origin = "http://127.0.0.1:5173";
    let body = client.get(format!("{origin}/api/auth/session")).send().await.ok()?.json::<serde_json::Value>().await.ok()?;
    (body.get("setupNeeded").is_some() && body.get("methods").is_some()).then(|| origin.to_owned())
}

impl Host {
    fn load(file: Option<PathBuf>) -> Self {
        let saved = file
            .as_ref()
            .and_then(|f| fs::read_to_string(f).ok())
            .and_then(|s| serde_json::from_str::<Device>(&s).ok())
            .filter(|d| valid_name(&d.name) && DEVICE_TYPES.contains(&d.kind.as_str()));
        let device = saved.unwrap_or_else(|| Device {
            name: computer_name(),
            kind: if has_battery() { "laptop" } else { "desktop" }.into(),
            synced: false,
        });
        // Earlier versions kept a shared host key in connection.json and a device secret in
        // host.key. Neither is used now: drop them, keeping only the address.
        if let Some(dir) = file.as_ref().and_then(|f| f.parent()) {
            let _ = fs::remove_file(dir.join("host.key"));
        }
        let connection = fixed_origin().map(|origin| Connection { origin }).or_else(|| {
            let path = file.as_ref()?.with_file_name("connection.json");
            let raw = fs::read_to_string(&path).ok()?;
            let mut saved = serde_json::from_str::<Connection>(&raw).ok()?;
            let origin = normalize(&saved.origin).ok()?;
            if raw.contains("\"key\"") || origin != saved.origin {
                saved.origin = origin;
                let _ = fs::write(&path, serde_json::to_string_pretty(&saved).unwrap_or_default());
            }
            Some(saved)
        });
        Host {
            bridge: Mutex::new(None),
            connection: Mutex::new(connection),
            device: Mutex::new(device),
            file,
            release_urls: Mutex::new(Vec::new()),
        }
    }

    fn status(&self) -> Status {
        let host = self.bridge.lock().unwrap();
        let dashboard = self.connection.lock().unwrap().as_ref().map(|c| c.origin.clone());
        let link = match (host.as_ref(), dashboard.as_deref()) {
            (Some(b), _) => b.state(),
            (None, Some(origin)) => bridge::LinkState::idle(credstore::load(origin).is_some()),
            _ => Default::default(),
        };
        Status {
            device: self.device.lock().unwrap().clone(),
            system_name: computer_name(),
            running: host.is_some(),
            link,
            dashboard,
            dashboard_fixed: fixed_origin().is_some(),
        }
    }

    fn save_connection(&self, connection: Connection) -> Result<(), String> {
        let file = self.file.as_ref().ok_or("Cannot locate host settings.")?.with_file_name("connection.json");
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("Couldn't save the dashboard: {e}"))?;
        }
        fs::write(&file, serde_json::to_string_pretty(&connection).map_err(|e| e.to_string())?)
            .map_err(|e| format!("Couldn't save the dashboard: {e}"))?;
        *self.connection.lock().unwrap() = Some(connection);
        Ok(())
    }
}

fn valid_name(name: &str) -> bool {
    let n = name.trim().chars().count();
    n > 0 && n <= NAME_LIMIT
}

/// The computer's name as the user typed it in Windows, not the upper-case NetBIOS form.
#[cfg(windows)]
fn computer_name() -> String {
    use windows_sys::Win32::System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW};
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    // SAFETY: buf holds len u16s; on success len is set to the characters written.
    let ok = unsafe { GetComputerNameExW(ComputerNameDnsHostname, buf.as_mut_ptr(), &mut len) };
    if ok != 0 && len > 0 {
        // Windows allows up to 63; clamp so Restore always passes the limit.
        return String::from_utf16_lossy(&buf[..len as usize]).chars().take(NAME_LIMIT).collect();
    }
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "This computer".into())
}

#[cfg(not(windows))]
fn computer_name() -> String {
    std::env::var("HOSTNAME").unwrap_or_else(|_| "This computer".into())
}

/// A system battery means a laptop or tablet; the icon starts as Laptop then.
#[cfg(windows)]
fn has_battery() -> bool {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    // SAFETY: SYSTEM_POWER_STATUS is plain data that the call fills in.
    let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetSystemPowerStatus(&mut status) } != 0;
    // 128 = no system battery, 255 = unknown.
    ok && status.BatteryFlag != 128 && status.BatteryFlag != 255
}

#[cfg(not(windows))]
fn has_battery() -> bool {
    false
}

#[tauri::command]
fn status(host: State<Host>) -> Status {
    host.status()
}

#[tauri::command]
async fn start(host: State<'_, Host>) -> Result<Status, String> {
    let known = host.connection.lock().unwrap().clone();
    // A dashboard address built into this copy of the app is trusted like a saved one.
    let built_in = option_env!("REMOTE_DEFAULT_DASHBOARD").and_then(|o| normalize(o).ok());
    let connection = match (known, built_in) {
        (Some(c), _) => c,
        (None, Some(origin)) => {
            host.save_connection(Connection { origin: origin.clone() })?;
            Connection { origin }
        }
        (None, None) => return Err("Set the dashboard address first.".into()),
    };
    let bridge = Bridge::start(&connection.origin)?;
    *host.bridge.lock().unwrap() = Some(Arc::new(bridge));
    Ok(host.status())
}

/// Stopping drops the link: the engine and any stream end at once.
#[tauri::command]
fn stop(host: State<Host>) -> Status {
    *host.bridge.lock().unwrap() = None;
    host.status()
}

/// Shows a new one-time code. Entering it in the dashboard's Add device pairs this computer.
#[tauri::command]
async fn pair(host: State<'_, Host>) -> Result<Status, String> {
    let bridge = host.bridge.lock().unwrap().clone().ok_or("Start Remote first.")?;
    let device = host.device.lock().unwrap().clone();
    bridge.pair(&device.name, &device.kind).await?;
    Ok(host.status())
}

#[tauri::command]
fn edit_device(host: State<Host>, name: String, kind: String) -> Result<Status, String> {
    let name = name.trim().to_string();
    if !valid_name(&name) {
        return Err(format!("Enter a name of 1 to {NAME_LIMIT} characters."));
    }
    if !DEVICE_TYPES.contains(&kind.as_str()) {
        return Err("Choose one of the listed icons.".into());
    }
    let device = Device { name, kind, synced: false };
    if let Some(file) = &host.file {
        let json = serde_json::to_string_pretty(&device).map_err(|e| e.to_string())?;
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("Couldn't save the device: {e}"))?;
        }
        fs::write(file, json).map_err(|e| format!("Couldn't save the device: {e}"))?;
    }
    *host.device.lock().unwrap() = device;
    Ok(host.status())
}

/// A dashboard found on this computer, to fill in the Dashboard dialog.
#[tauri::command]
async fn suggest_dashboard() -> Option<String> {
    find_local().await
}

/// Saves the dashboard address. Pairing with it is a separate step.
#[tauri::command]
fn set_dashboard(host: State<Host>, address: String) -> Result<Status, String> {
    if fixed_origin().is_some() {
        return Err("REMOTE_ORIGIN sets the dashboard for this session.".into());
    }
    if host.bridge.lock().unwrap().is_some() {
        return Err("Stop Remote before changing the dashboard.".into());
    }
    host.save_connection(Connection { origin: normalize(&address)? })?;
    Ok(host.status())
}

// ---------- updates ----------
// Same rules as packages/shared/releases.ts in the dashboard: published, stable releases whose tag holds a
// version newer than this app's (tauri.conf.json), newest first.

/// The repository whose releases are checked. REMOTE_UPDATE_REPO overrides it.
const UPDATE_REPO: &str = "useremote/remote";

#[derive(Deserialize)]
struct GitHubRelease {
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

#[derive(Clone, Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Release {
    version: String,
    name: String,
    /// The release body, in Markdown. The window renders it as plain text.
    notes: String,
    url: String,
    published_at: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReleaseCheck {
    current: String,
    releases: Vec<Release>,
}

type Version = (u64, u64, u64, String);

/// Finds 1.2.3 (or 1.2.3-beta.1) anywhere in a tag, so v1.2.3 and remote-1.2.3 both work.
fn parse_version(tag: &str) -> Option<Version> {
    let bytes = tag.as_bytes();
    for start in 0..bytes.len() {
        if !bytes[start].is_ascii_digit() || (start > 0 && bytes[start - 1].is_ascii_digit()) {
            continue;
        }
        let rest = &tag[start..];
        let mut parts = rest.splitn(3, '.');
        let (Some(a), Some(b), Some(tail)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        let (Ok(major), Ok(minor), Ok(patch)) = (a.parse(), b.parse(), tail[..digits].parse()) else { continue };
        let pre = tail[digits..]
            .strip_prefix('-')
            .map(|p| p.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-').collect())
            .unwrap_or_default();
        return Some((major, minor, patch, pre));
    }
    None
}

fn compare_versions(a: &Version, b: &Version) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)).then_with(|| match (a.3.is_empty(), b.3.is_empty()) {
        (true, true) => Equal,
        // A pre-release sorts before the release it leads up to.
        (true, false) => Greater,
        (false, true) => Less,
        (false, false) => a.3.cmp(&b.3),
    })
}

fn newer_releases(current: &str, list: Vec<GitHubRelease>) -> Vec<Release> {
    let Some(now) = parse_version(current) else { return Vec::new() };
    let mut found: Vec<(Version, GitHubRelease)> = list
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| parse_version(&r.tag_name).map(|v| (v, r)))
        .filter(|(v, _)| compare_versions(v, &now).is_gt())
        .collect();
    found.sort_by(|a, b| compare_versions(&b.0, &a.0));
    found
        .into_iter()
        .map(|(v, r)| Release {
            version: if v.3.is_empty() { format!("{}.{}.{}", v.0, v.1, v.2) } else { format!("{}.{}.{}-{}", v.0, v.1, v.2, v.3) },
            name: r.name.filter(|n| !n.trim().is_empty()).map(|n| n.trim().to_string()).unwrap_or_else(|| r.tag_name.clone()),
            notes: r.body.unwrap_or_default(),
            url: r.html_url,
            published_at: r.published_at.unwrap_or_default(),
        })
        .collect()
}

async fn fetch_releases(repo: &str, token: Option<&str>) -> Result<Vec<GitHubRelease>, String> {
    let client = reqwest::Client::builder()
        .user_agent("Remote-host")
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let mut request = client
        .get(format!("https://api.github.com/repos/{repo}/releases?per_page=30"))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.map_err(|_| "Couldn't reach GitHub to check for updates.".to_string())?;
    let status = response.status();
    if !status.is_success() {
        // Same wording as checkFailure in packages/shared/releases.ts.
        let setting = "REMOTE_UPDATE_TOKEN in this computer's environment";
        return Err(match (status.as_u16(), token.is_some()) {
            (404, false) => format!("The GitHub repository {repo} is private, so Remote can't read its releases. Set {setting} to a token that can read it."),
            (404, true) => format!("GitHub couldn't find {repo}, or the token in {setting} can't read it."),
            (401, _) => format!("GitHub didn't accept the token in {setting}."),
            (403 | 429, _) => "GitHub is limiting requests right now. Remote tries again in a few minutes.".into(),
            (code, _) => format!("GitHub answered {code} for {repo}."),
        });
    }
    response.json().await.map_err(|e| format!("GitHub's answer wasn't readable: {e}"))
}

#[tauri::command]
async fn check_update(app: AppHandle, host: State<'_, Host>) -> Result<ReleaseCheck, String> {
    #[cfg(debug_assertions)]
    if std::env::var_os("REMOTE_TEST_DIR").is_some() {
        return Ok(ReleaseCheck { current: app.package_info().version.to_string(), releases: vec![] });
    }
    let current = app.package_info().version.to_string();
    let repo = std::env::var("REMOTE_UPDATE_REPO").unwrap_or_else(|_| UPDATE_REPO.into());
    let token = std::env::var("REMOTE_UPDATE_TOKEN").or_else(|_| std::env::var("GITHUB_TOKEN")).ok();
    let releases = newer_releases(&current, fetch_releases(&repo, token.as_deref()).await?);
    *host.release_urls.lock().unwrap() = releases.iter().map(|r| r.url.clone()).collect();
    Ok(ReleaseCheck { current, releases })
}

#[tauri::command]
fn install_update(version: String) -> Result<Status, String> {
    // Services stop and restart around the install once it exists.
    Err(format!("Installing updates isn't set up yet. Download Remote {version} from GitHub instead."))
}

/// Opens a release page from the last check in the default browser.
#[tauri::command]
fn open_release(host: State<Host>, url: String) -> Result<(), String> {
    if !host.release_urls.lock().unwrap().contains(&url) {
        return Err("That isn't a release from the last update check.".into());
    }
    #[cfg(windows)]
    std::process::Command::new("explorer").arg(&url).spawn().map_err(|e| format!("Couldn't open the browser: {e}"))?;
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = app.path().app_config_dir().ok();
            #[cfg(debug_assertions)]
            let dir = std::env::var_os("REMOTE_TEST_DIR").map(PathBuf::from).or(dir);
            let file = dir.map(|d| d.join("device.json"));
            app.manage(Host::load(file));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![status, start, stop, pair, edit_device, set_dashboard,
            suggest_dashboard, check_update, install_update, open_release])
        .run(tauri::generate_context!())
        .expect("Remote could not start");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, draft: bool, prerelease: bool) -> GitHubRelease {
        GitHubRelease {
            tag_name: tag.into(),
            name: None,
            body: Some(format!("Notes for {tag}")),
            html_url: format!("https://github.com/o/r/releases/tag/{tag}"),
            published_at: None,
            draft,
            prerelease,
        }
    }

    #[test]
    fn reads_versions_from_tags() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3, String::new())));
        assert_eq!(parse_version("remote-10.0.42"), Some((10, 0, 42, String::new())));
        assert_eq!(parse_version("v2.0.0-beta.1"), Some((2, 0, 0, "beta.1".into())));
        assert_eq!(parse_version("latest"), None);
        assert_eq!(parse_version("v1.2"), None);
    }

    #[test]
    fn orders_versions() {
        let v = |s: &str| parse_version(s).unwrap();
        assert!(compare_versions(&v("0.10.0"), &v("0.9.9")).is_gt());
        assert!(compare_versions(&v("1.0.0"), &v("1.0.0-rc.1")).is_gt());
        assert!(compare_versions(&v("1.0.0"), &v("1.0.0")).is_eq());
    }

    #[test]
    fn keeps_only_newer_stable_releases_newest_first() {
        let list = vec![
            release("v0.1.0", false, false),
            release("v0.3.0", false, false),
            release("v0.2.0", false, false),
            release("v0.4.0", true, false),
            release("v0.5.0-beta.1", false, true),
            release("nightly", false, false),
        ];
        let found = newer_releases("0.1.0", list);
        assert_eq!(found.iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["0.3.0", "0.2.0"]);
        assert_eq!(found[0].name, "v0.3.0");
    }

    /// Reads a real repository's releases. `cargo test -- --ignored` with network access.
    #[test]
    #[ignore]
    fn reads_github_releases() {
        let repo = std::env::var("REMOTE_UPDATE_TEST_REPO").unwrap_or_else(|_| "tauri-apps/tauri".into());
        let list = tauri::async_runtime::block_on(fetch_releases(&repo, None)).expect("GitHub releases");
        assert!(!newer_releases("0.0.1", list).is_empty());
    }
}
