//! Remote Server: the desktop window for the remote-server CLI.
//!
//! Every server action runs the CLI (apps/server/cli/main.ts) with `--json` and hands its one JSON answer to the
//! window. The CLI is the single source of truth for starting, stopping, settings, diagnostics, backups and logs, and
//! keeps working when this app isn't running. The app adds what a CLI can't: native file dialogs, showing files in the
//! file manager, the notification area icon, and staying open when its window closes. The window never passes a file
//! path: file actions are typed operations whose paths come from the CLI or a native dialog.
//!
//! Node: REMOTE_SERVER_NODE, then `node/node.exe` beside the app (bundled by the installer, see docs/server.md), then
//! `node` from PATH. The CLI: REMOTE_SERVER_CLI, then `server/apps/server/cli/main.ts` beside the app (bundled), then
//! the checkout's apps/server/cli. One copy runs per Windows user: a second launch shows the first one's window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;
use tauri::{
    AppHandle, Manager,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_dialog::DialogExt;

static KEEP_RUNNING: AtomicBool = AtomicBool::new(true);
static QUITTING: AtomicBool = AtomicBool::new(false);

/// The CLI commands the window may run. `open` is left out: the app shows files itself.
const ALLOWED: &[&str] = &["start", "stop", "restart", "status", "setup", "diagnose", "fix", "logs", "backup", "db", "config", "version"];

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf))
}

fn node_path() -> PathBuf {
    if let Some(p) = std::env::var_os("REMOTE_SERVER_NODE") {
        return PathBuf::from(p);
    }
    let bundled = exe_dir().map(|d| d.join("node").join(if cfg!(windows) { "node.exe" } else { "node" }));
    match bundled {
        Some(p) if p.is_file() => p,
        _ => PathBuf::from("node"),
    }
}

fn cli_path() -> PathBuf {
    if let Some(p) = std::env::var_os("REMOTE_SERVER_CLI") {
        return PathBuf::from(p);
    }
    match exe_dir().map(|d| d.join("server").join("apps").join("server").join("cli").join("main.ts")) {
        Some(p) if p.is_file() => p,
        _ => PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../cli/main.ts")),
    }
}

/// The command line for the CLI, with a hidden console on Windows.
fn cli_command(args: &[String]) -> Command {
    let mut cmd = Command::new(node_path());
    cmd.arg(cli_path()).args(args);
    if let Ok(exe) = std::env::current_exe() {
        // The CLI writes this into the sign-in entry, so start at sign-in opens the app rather than a console.
        cmd.env("REMOTE_SERVER_APP", exe);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn run_cli(args: Vec<String>) -> Result<Value, String> {
    run_cli_unchecked(cli_args(&args)?)
}

/// Runs the CLI with arguments Rust built itself (paths from a native dialog), past the window's checks.
fn run_cli_unchecked(args: Vec<String>) -> Result<Value, String> {
    let out = cli_command(&args).output().map_err(|e| format!("Couldn't run the remote-server CLI with Node ({e}). Install Node 26, or reinstall Remote Server."))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let last = text.lines().rev().find(|l| l.trim_start().starts_with('{')).unwrap_or("");
    let value: Value = serde_json::from_str(last).map_err(|_| {
        let err = String::from_utf8_lossy(&out.stderr);
        format!("The CLI gave no answer. {}", err.trim())
    })?;
    if value.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(value)
    } else {
        Err(value.get("error").and_then(Value::as_str).unwrap_or("The command failed.").to_string())
    }
}

#[tauri::command]
async fn cli(args: Vec<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || run_cli(args)).await.map_err(|e| e.to_string())?
}

// ---------- files ----------
//
// The window never names a path. Each file action is a typed operation whose path Rust gets from the CLI (the data
// folder, the database, the backups folder) or from a native dialog the person answers, so a compromised page can't
// open, reveal, read or write anything else.

/// A backup id as the CLI makes them (backup.ts).
fn is_backup_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("remote-") else { return false };
    let parts: Vec<&str> = rest.split('-').collect();
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    let kind = |s: &[&str]| matches!(s, ["manual"] | ["automatic"] | ["before", "restore"]);
    match parts.as_slice() {
        [d, t, tail @ ..] if digits(d, 8) && digits(t, 6) => match tail {
            [n, k @ ..] if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => kind(k),
            k => kind(k),
        },
        _ => false,
    }
}

/// Checks the window's arguments: a known command first, and `--json` added here, never by the window. Commands that
/// take a file path are refused: those go through the typed operations below.
fn cli_args(args: &[String]) -> Result<Vec<String>, String> {
    let first = args.first().ok_or("No command.")?;
    if !ALLOWED.contains(&first.as_str()) {
        return Err(format!("Not a Remote Server command: {first}"));
    }
    if args.iter().any(|a| a == "--follow" || a == "-f") {
        return Err("Follow logs in the console instead.".into());
    }
    if args.iter().any(|a| a == "--data-dir" || a.starts_with("--data-dir=")) {
        return Err("The app always uses its own data folder.".into());
    }
    let words: Vec<&str> = args.iter().map(String::as_str).filter(|a| !a.starts_with("--")).collect();
    match words.as_slice() {
        ["backup", "export", ..] | ["diagnose", "export", ..] => return Err("Use the app's Export button.".into()),
        ["backup", "restore", id, ..] if !is_backup_id(id) => return Err("Restore from a file with the app's Restore from file button.".into()),
        _ => {}
    }
    let mut out: Vec<String> = args.iter().filter(|a| a.as_str() != "--json").cloned().collect();
    out.push("--json".into());
    Ok(out)
}

fn cli_string(args: &[&str], key: &str) -> Result<String, String> {
    let value = run_cli(args.iter().map(|a| a.to_string()).collect())?;
    value.get(key).and_then(Value::as_str).map(str::to_string).ok_or_else(|| format!("The CLI didn't say where {key} is."))
}

/// The program and arguments that show a file selected in its folder.
fn reveal_command(path: &str) -> (String, Vec<String>) {
    if cfg!(windows) {
        ("explorer.exe".into(), vec![format!("/select,{path}")])
    } else if cfg!(target_os = "macos") {
        ("open".into(), vec!["-R".into(), path.into()])
    } else {
        let folder = Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| path.into());
        ("xdg-open".into(), vec![folder])
    }
}

fn folder_command(path: &str) -> (String, Vec<String>) {
    if cfg!(windows) {
        ("explorer.exe".into(), vec![path.into()])
    } else if cfg!(target_os = "macos") {
        ("open".into(), vec![path.into()])
    } else {
        ("xdg-open".into(), vec![path.into()])
    }
}

fn spawn_detached((program, args): (String, Vec<String>)) -> Result<(), String> {
    Command::new(&program).args(&args).spawn().map(|_| ()).map_err(|e| format!("Couldn't run {program}: {e}"))
}

/// Whether Windows has an app for this file's type.
#[cfg(windows)]
fn has_association(path: &str) -> bool {
    use windows_sys::Win32::UI::Shell::{ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_EXECUTABLE, AssocQueryStringW};
    let Some(ext) = Path::new(path).extension() else { return false };
    let ext: Vec<u16> = format!(".{}", ext.to_string_lossy()).encode_utf16().chain([0]).collect();
    let verb: Vec<u16> = "open".encode_utf16().chain([0]).collect();
    let mut len: u32 = 0;
    // SAFETY: null-terminated UTF-16 strings that live through the call; a null output buffer asks only for the length.
    let hr = unsafe { AssocQueryStringW(ASSOCF_INIT_IGNOREUNKNOWN as _, ASSOCSTR_EXECUTABLE, ext.as_ptr(), verb.as_ptr(), std::ptr::null_mut(), &mut len) };
    hr >= 0 && len > 1
}

/// What "Open file" runs: the associated app, Windows' Open with chooser when there is none, or a message.
fn open_file_plan(path: &str, associated: bool) -> Result<(String, Vec<String>), String> {
    if cfg!(windows) {
        if associated {
            Ok(("explorer.exe".into(), vec![path.into()]))
        } else {
            Ok(("rundll32.exe".into(), vec!["shell32.dll,OpenAs_RunDLL".into(), path.into()]))
        }
    } else if cfg!(target_os = "macos") {
        Ok(("open".into(), vec![path.into()]))
    } else if associated {
        Ok(("xdg-open".into(), vec![path.into()]))
    } else {
        Err("No app opens this file type. Install a SQLite viewer, such as DB Browser for SQLite.".into())
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// The database must exist before anything opens or shows it: Explorer would otherwise open a default folder and
/// the Open with chooser would offer to open nothing.
fn existing_database(path: &str) -> Result<&str, String> {
    if Path::new(path).is_file() {
        Ok(path)
    } else {
        Err("There is no database yet. It is created when the server first records activity.".into())
    }
}

/// What "Open file" runs for the database and what it answers: "opened" (its app), or "open-with" (Windows asks).
fn open_database_plan(path: &str, associated: bool) -> Result<((String, Vec<String>), &'static str), String> {
    let path = existing_database(path)?;
    Ok((open_file_plan(path, associated)?, if associated { "opened" } else { "open-with" }))
}

/// Opens the activity database with its app. Answers "opened" or "open-with" (Windows asked which app to use).
#[tauri::command]
async fn open_database() -> Result<String, String> {
    blocking(|| {
        let path = cli_string(&["db", "path"], "path")?;
        #[cfg(windows)]
        let associated = has_association(&path);
        #[cfg(not(windows))]
        let associated = true;
        let (command, answer) = open_database_plan(&path, associated)?;
        spawn_detached(command)?;
        Ok(answer.into())
    })
    .await
}

/// Shows the activity database selected in its folder.
#[tauri::command]
async fn show_database() -> Result<(), String> {
    blocking(|| {
        let path = cli_string(&["db", "path"], "path")?;
        spawn_detached(reveal_command(existing_database(&path)?))
    })
    .await
}

#[tauri::command]
async fn open_data_folder() -> Result<(), String> {
    blocking(|| spawn_detached(folder_command(&cli_string(&["version"], "dataDir")?))).await
}

#[tauri::command]
async fn open_backups_folder() -> Result<(), String> {
    blocking(|| {
        let dir = cli_string(&["backup", "list"], "dir")?;
        std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't make {dir}: {e}"))?;
        spawn_detached(folder_command(&dir))
    })
    .await
}

fn save_dialog(app: &AppHandle, name: &str, kind: &str) -> Option<PathBuf> {
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let mut dialog = app.dialog().file().set_file_name(name);
    if !ext.is_empty() {
        dialog = dialog.add_filter(kind, &[ext.as_str()]);
    }
    dialog.blocking_save_file().and_then(|p| p.into_path().ok())
}

/// Copies a backup to a file the person chooses. Answers the file, or null when they cancel.
#[tauri::command]
async fn export_backup(app: AppHandle, id: String) -> Result<Option<String>, String> {
    if !is_backup_id(&id) {
        return Err("That isn't a backup.".into());
    }
    blocking(move || {
        let Some(path) = save_dialog(&app, &format!("{id}.rsbak"), "Remote Server backup") else { return Ok(None) };
        let path = path.to_string_lossy().into_owned();
        let mut args = vec!["backup".to_string(), "export".into(), id, path];
        args.push("--json".into());
        run_cli_unchecked(args).map(|v| v.get("file").and_then(Value::as_str).map(str::to_string))
    })
    .await
}

/// Saves a diagnostics report, secrets removed by the CLI, where the person chooses.
#[tauri::command]
async fn export_diagnostics(app: AppHandle) -> Result<Option<String>, String> {
    blocking(move || {
        let name = format!("remote-server-diagnostics-{}.json", today());
        let Some(path) = save_dialog(&app, &name, "Diagnostics report") else { return Ok(None) };
        let args = vec!["diagnose".to_string(), "export".into(), path.to_string_lossy().into_owned(), "--json".into()];
        run_cli_unchecked(args).map(|v| v.get("file").and_then(Value::as_str).map(str::to_string))
    })
    .await
}

/// Saves the log lines the window shows, where the person chooses.
#[tauri::command]
async fn save_logs(app: AppHandle, text: String) -> Result<Option<String>, String> {
    blocking(move || {
        let Some(path) = save_dialog(&app, "remote-server-logs.txt", "Text") else { return Ok(None) };
        std::fs::write(&path, text).map_err(|e| format!("Couldn't save {}: {e}", path.display()))?;
        Ok(Some(path.to_string_lossy().into_owned()))
    })
    .await
}

/// Restores a backup file the person picks. Answers the CLI's result, or null when they cancel.
#[tauri::command]
async fn restore_backup_file(app: AppHandle) -> Result<Option<Value>, String> {
    blocking(move || {
        let Some(path) = app.dialog().file().add_filter("Remote Server backup", &["rsbak"]).blocking_pick_file().and_then(|p| p.into_path().ok()) else {
            return Ok(None);
        };
        let args = vec!["backup".to_string(), "restore".into(), path.to_string_lossy().into_owned(), "--yes".into(), "--json".into()];
        run_cli_unchecked(args).map(Some)
    })
    .await
}

/// Today's date as YYYY-MM-DD, in UTC, for file names.
fn today() -> String {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 86400).unwrap_or(0) as i64;
    // Civil from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Whether the window may open this address: an https page, or the dashboard on this computer over http.
fn url_allowed(url: &str) -> bool {
    match tauri::Url::parse(url) {
        Ok(u) => match u.scheme() {
            "https" => u.host_str().is_some() && u.username().is_empty() && u.password().is_none(),
            "http" => matches!(u.host_str(), Some("localhost" | "127.0.0.1")) && u.username().is_empty() && u.password().is_none(),
            _ => false,
        },
        Err(_) => false,
    }
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    if !url_allowed(&url) {
        return Err("Only the dashboard's address opens from here.".into());
    }
    if cfg!(windows) {
        // rundll32 hands the URL to the default browser without a console or cmd's quoting rules.
        spawn_detached(("rundll32.exe".into(), vec!["url.dll,FileProtocolHandler".into(), url]))
    } else if cfg!(target_os = "macos") {
        spawn_detached(("open".into(), vec![url]))
    } else {
        spawn_detached(("xdg-open".into(), vec![url]))
    }
}

/// The terminal that runs `remote-server logs --follow`: Windows Terminal, then PowerShell; Terminal.app; $TERMINAL
/// or x-terminal-emulator. Paths are passed as arguments, never pasted into a script: AppleScript gets them as `argv`
/// and quotes them itself (`quoted form of`), and PowerShell gets them single-quoted with quotes doubled.
fn console_command(node: &str, cli: &str, has_wt: bool) -> (String, Vec<String>) {
    if cfg!(windows) {
        if has_wt {
            ("wt.exe".into(), vec!["--title".into(), "Remote Server".into(), node.into(), cli.into(), "logs".into(), "--follow".into()])
        } else {
            ("powershell.exe".into(), vec!["-NoExit".into(), "-Command".into(), format!("& '{}' '{}' logs --follow", node.replace('\'', "''"), cli.replace('\'', "''"))])
        }
    } else if cfg!(target_os = "macos") {
        let script = [
            "on run argv",
            "tell application \"Terminal\" to do script (quoted form of (item 1 of argv)) & \" \" & (quoted form of (item 2 of argv)) & \" logs --follow\"",
            "end run",
        ];
        let mut args: Vec<String> = script.iter().flat_map(|line| ["-e".to_string(), line.to_string()]).collect();
        args.push(node.into());
        args.push(cli.into());
        ("osascript".into(), args)
    } else {
        let term = std::env::var("TERMINAL").unwrap_or_else(|_| "x-terminal-emulator".into());
        (term, vec!["-e".into(), node.into(), cli.into(), "logs".into(), "--follow".into()])
    }
}

#[tauri::command]
fn open_console() -> Result<(), String> {
    let node = node_path().to_string_lossy().into_owned();
    let cli = cli_path().to_string_lossy().into_owned();
    let has_wt = cfg!(windows) && Command::new("where.exe").arg("wt.exe").output().is_ok_and(|o| o.status.success());
    spawn_detached(console_command(&node, &cli, has_wt))
}

#[tauri::command]
fn set_keep_running(on: bool) {
    KEEP_RUNNING.store(on, Ordering::SeqCst);
}

#[tauri::command]
fn quit(app: AppHandle) {
    QUITTING.store(true, Ordering::SeqCst);
    app.exit(0);
}

// ---------- crash recovery ----------
//
// While the app runs it checks the server every CHECK_EVERY and starts it again when `status` says it stopped without
// being asked (a crash, or ended from outside: lifecycle.ts crashed). At most RESTARTS_PER_WINDOW starts in
// RESTART_WINDOW, so a server that can't start (a port taken, a damaged file) isn't restarted in a loop; the window
// then shows it stopped unexpectedly and Diagnostics says why. A stop the person asked for is never undone.

const CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(30);
const RESTART_WINDOW: std::time::Duration = std::time::Duration::from_secs(10 * 60);
const RESTARTS_PER_WINDOW: usize = 3;

/// Whether another automatic start fits in the window, recording it when it does.
fn may_restart(starts: &mut std::collections::VecDeque<std::time::Instant>, now: std::time::Instant) -> bool {
    while starts.front().is_some_and(|t| now.duration_since(*t) >= RESTART_WINDOW) {
        starts.pop_front();
    }
    if starts.len() >= RESTARTS_PER_WINDOW {
        return false;
    }
    starts.push_back(now);
    true
}

fn supervise() {
    let mut starts = std::collections::VecDeque::new();
    loop {
        std::thread::sleep(CHECK_EVERY);
        if QUITTING.load(Ordering::SeqCst) {
            return;
        }
        let Ok(status) = run_cli(vec!["status".into()]) else { continue };
        if status.get("stoppedUnexpectedly").and_then(Value::as_bool) == Some(true) && may_restart(&mut starts, std::time::Instant::now()) {
            let _ = run_cli(vec!["start".into()]);
        }
    }
}

// ---------- window and tray ----------

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Remote Server", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("Remote Server")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main(app),
            "quit" => {
                QUITTING.store(true, Ordering::SeqCst);
                // The server keeps running: it is a separate process, stopped only by Stop.
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

/// One running copy per Windows user. A second launch asks the first to show its window, unless it was started
/// minimized (at sign-in), and exits: two copies would each start the server and draw two icons. Returns false when
/// another copy runs. `Local\` names are this session's.
#[cfg(windows)]
fn claim_instance(show_first: bool, on_show: impl Fn() + Send + 'static) -> bool {
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject},
    };
    let wide: Vec<u16> = instance_name().encode_utf16().chain([0]).collect();
    // SAFETY: a NUL-terminated name and default security. The handle stays open for the life of the process.
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, wide.as_ptr()) };
    if event.is_null() {
        return true; // Can't tell: run rather than refuse to start.
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        if show_first {
            // SAFETY: a valid event handle from CreateEventW.
            unsafe { SetEvent(event) };
        }
        return false;
    }
    let handle = event as usize;
    std::thread::spawn(move || {
        // SAFETY: the handle is never closed while the process runs.
        while unsafe { WaitForSingleObject(handle as _, INFINITE) } == 0 {
            on_show();
        }
    });
    true
}

#[cfg(not(windows))]
fn claim_instance(_: bool, _: impl Fn() + Send + 'static) -> bool {
    true
}

/// The instance event's name. Test runs (REMOTE_SERVER_INSTANCE) use their own.
fn instance_name() -> String {
    match std::env::var("REMOTE_SERVER_INSTANCE") {
        Ok(suffix) if cfg!(debug_assertions) && !suffix.is_empty() => format!("Local\\dev.remote.server.open.{suffix}"),
        _ => "Local\\dev.remote.server.open".into(),
    }
}

static APP: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let minimized = args.iter().any(|a| a == "--minimized");
    let autostart = args.iter().any(|a| a == "--autostart");
    let first = claim_instance(!minimized, || {
        if let Some(app) = APP.get() {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || show_main(&handle));
        }
    });
    if !first {
        return;
    }
    tauri::Builder::default()
        // The window only ever shows its own page.
        .plugin(tauri::plugin::Builder::<tauri::Wry>::new("local-navigation")
            .on_navigation(|_, url| {
                matches!((url.scheme(), url.host_str()), ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost")))
                    && matches!(url.path(), "/" | "/index.html")
            }).build())
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let _ = APP.set(app.handle().clone());
            let tray = build_tray(app.handle()).is_ok();
            std::thread::spawn(supervise);
            if autostart {
                // Started at sign-in: bring the server up whether or not the window shows.
                std::thread::spawn(|| {
                    let _ = run_cli(vec!["start".into()]);
                });
            }
            if let Some(window) = app.get_webview_window("main") {
                if !(minimized && tray) {
                    window.show()?;
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if KEEP_RUNNING.load(Ordering::SeqCst) && !QUITTING.load(Ordering::SeqCst) && window.app_handle().tray_by_id("main").is_some() {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![cli, open_database, show_database, open_data_folder, open_backups_folder, export_backup,
            export_diagnostics, save_logs, restore_backup_file, open_url, open_console, set_keep_running, quit])
        .run(tauri::generate_context!())
        .expect("Remote Server could not start");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_with_paths_are_refused_from_the_window() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(cli_args(&v(&["backup", "export", "remote-20261218-093000-manual", r"C:\Users\x\evil.rsbak"])).is_err());
        assert!(cli_args(&v(&["diagnose", "export", r"C:\Windows\x.json"])).is_err());
        assert!(cli_args(&v(&["backup", "restore", r"\\server\share\x.rsbak", "--yes"])).is_err());
        assert!(cli_args(&v(&["backup", "restore", "../x.rsbak"])).is_err());
        assert!(cli_args(&v(&["status", "--data-dir", r"C:\other"])).is_err());
        assert!(cli_args(&v(&["status", "--data-dir=C:\\other"])).is_err());
        assert!(cli_args(&v(&["backup", "restore", "remote-20261218-093000-manual", "--yes"])).is_ok());
        assert!(cli_args(&v(&["backup", "restore", "remote-20261218-093000-2-before-restore", "--yes"])).is_ok());
        assert!(cli_args(&v(&["diagnose"])).is_ok());
    }

    #[test]
    fn backup_ids() {
        assert!(is_backup_id("remote-20261218-093000-manual"));
        assert!(is_backup_id("remote-20261218-093000-automatic"));
        assert!(is_backup_id("remote-20261218-093000-12-before-restore"));
        assert!(!is_backup_id("remote-20261218-093000-other"));
        assert!(!is_backup_id("remote-2026121-093000-manual"));
        assert!(!is_backup_id("C:\\x.rsbak"));
        assert!(!is_backup_id("remote-20261218-093000-manual/../../x"));
    }

    #[test]
    fn macos_console_passes_paths_as_arguments() {
        if cfg!(target_os = "macos") {
            let (program, args) = console_command("/n\"ode", "/a b/it's\"; do shell script \"x", false);
            assert_eq!(program, "osascript");
            assert!(args.iter().filter(|a| a.as_str() != "-e").take(3).all(|a| !a.contains("it's")), "no path inside the script");
            assert_eq!(&args[args.len() - 2..], &["/n\"ode".to_string(), "/a b/it's\"; do shell script \"x".to_string()]);
        }
    }

    #[test]
    fn today_is_a_date() {
        let t = today();
        assert_eq!(t.len(), 10);
        assert!(t.starts_with("20"));
    }

    #[test]
    fn only_known_commands_run_and_json_is_added_here() {
        assert_eq!(cli_args(&["status".into()]).unwrap(), vec!["status", "--json"]);
        assert_eq!(cli_args(&["backup".into(), "list".into(), "--json".into()]).unwrap(), vec!["backup", "list", "--json"]);
        assert!(cli_args(&["open".into(), "data".into()]).is_err());
        assert!(cli_args(&["node".into()]).is_err());
        assert!(cli_args(&[]).is_err());
        assert!(cli_args(&["logs".into(), "--follow".into()]).is_err());
    }

    #[test]
    fn file_commands() {
        let db = r"C:\Data\auth.json.activity.sqlite";
        if cfg!(windows) {
            assert_eq!(reveal_command(db), ("explorer.exe".to_string(), vec![format!("/select,{db}")]));
            assert_eq!(open_file_plan(db, true).unwrap(), ("explorer.exe".to_string(), vec![db.to_string()]));
            assert_eq!(open_file_plan(db, false).unwrap(), ("rundll32.exe".to_string(), vec!["shell32.dll,OpenAs_RunDLL".to_string(), db.to_string()]));
            assert_eq!(folder_command(r"C:\Data").0, "explorer.exe");
            let (program, args) = console_command(r"C:\node\node.exe", r"C:\it's\main.ts", false);
            assert_eq!(program, "powershell.exe");
            assert!(args[2].contains("'C:\\it''s\\main.ts' logs --follow"));
            assert_eq!(console_command("node", "cli", true).0, "wt.exe");
        }
    }

    #[test]
    fn crash_restarts_are_limited_per_window() {
        use std::time::{Duration, Instant};
        let mut starts = std::collections::VecDeque::new();
        let t = Instant::now();
        assert!(may_restart(&mut starts, t));
        assert!(may_restart(&mut starts, t + Duration::from_secs(30)));
        assert!(may_restart(&mut starts, t + Duration::from_secs(60)));
        assert!(!may_restart(&mut starts, t + Duration::from_secs(90)), "a fourth start within ten minutes waits");
        assert!(!may_restart(&mut starts, t + RESTART_WINDOW - Duration::from_secs(1)));
        assert!(may_restart(&mut starts, t + RESTART_WINDOW), "the first start has left the window");
        assert_eq!(starts.len(), RESTARTS_PER_WINDOW);
    }

    #[test]
    fn the_database_opens_only_once_it_exists() {
        let dir = std::env::temp_dir().join(format!("remote-server-db-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("auth.json.activity.sqlite");
        let path = db.to_string_lossy().into_owned();
        let _ = std::fs::remove_file(&db);
        assert!(open_database_plan(&path, true).unwrap_err().contains("no database yet"));
        assert!(existing_database(&path).is_err(), "show in folder waits for the file too");
        assert!(existing_database(&dir.to_string_lossy()).is_err(), "a folder isn't the database");
        std::fs::write(&db, b"SQLite format 3\0").unwrap();
        let (command, answer) = open_database_plan(&path, true).unwrap();
        assert_eq!(answer, "opened");
        assert_eq!(command, open_file_plan(&path, true).unwrap());
        if cfg!(windows) {
            // No app for the type: Windows' Open with chooser, never an error or a guess.
            let (command, answer) = open_database_plan(&path, false).unwrap();
            assert_eq!(answer, "open-with");
            assert_eq!(command, ("rundll32.exe".to_string(), vec!["shell32.dll,OpenAs_RunDLL".to_string(), path.clone()]));
            assert_eq!(reveal_command(existing_database(&path).unwrap()), ("explorer.exe".to_string(), vec![format!("/select,{path}")]));
        } else if !cfg!(target_os = "macos") {
            assert!(open_database_plan(&path, false).unwrap_err().contains("SQLite viewer"));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn association_lookup_tells_known_from_unknown_types() {
        assert!(!has_association(r"C:\x\file.remote-no-such-type-7f3a"), "an unregistered type has no app");
        assert!(!has_association(r"C:\x\no-extension"), "no extension, no app");
        // Every Windows install opens .txt files.
        assert!(has_association(r"C:\x\notes.txt"));
    }

    #[cfg(windows)]
    #[test]
    fn a_second_copy_hands_over_to_the_first() {
        use std::sync::{Arc, atomic::AtomicUsize};
        // SAFETY of the environment change: this test is the only one that reads REMOTE_SERVER_INSTANCE.
        unsafe { std::env::set_var("REMOTE_SERVER_INSTANCE", format!("test.{}", std::process::id())) };
        let shown = Arc::new(AtomicUsize::new(0));
        let counter = shown.clone();
        assert!(claim_instance(true, move || { counter.fetch_add(1, Ordering::SeqCst); }), "the first copy runs");
        assert!(!claim_instance(false, || {}), "a minimized second copy exits without showing the first");
        assert!(!claim_instance(true, || {}), "a second copy exits");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while shown.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(shown.load(Ordering::SeqCst), 1, "only the shown launch brings the first window forward");
    }

    #[test]
    fn open_url_only_allows_the_dashboard() {
        assert!(open_url("file:///C:/Windows".into()).is_err());
        assert!(open_url("javascript:alert(1)".into()).is_err());
        assert!(open_url("http://example.com".into()).is_err());
        assert!(!url_allowed("http://localhost:@evil.example/"), "user info can't smuggle another host");
        assert!(!url_allowed("http://localhost.evil.example:5173/"));
        assert!(url_allowed("http://localhost:5173/#setup=ABCD-EFGH"));
        assert!(url_allowed("https://192.168.1.20:5173/#setup=ABCD"));
        assert!(!url_allowed("https://user:pw@192.168.1.20/"));
    }
}
