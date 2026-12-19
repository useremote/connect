//! The data schema of the app's settings folder (%APPDATA%\dev.remote.host).
//!
//! `data-version.json` records the schema that last wrote the folder. At startup:
//! - a newer schema than this build reads: Remote refuses to run and says why, so an older or downgraded build never
//!   rewrites data it doesn't understand;
//! - an older schema (or none, from before the marker): the settings and opt-in files are copied to
//!   backups\<schema>-<time>\ first (the newest BACKUPS are kept), then migrated, then the marker is written.
//!
//! DATA_SCHEMA is also written into each release manifest (`dataSchema`, .github/release-manifest.mjs), so the app only
//! offers to install an older release when that release reads this computer's data.
//!
//! Rollback: install the previous version. If it refuses to start because the data is newer, restore the files from
//! the newest backups\<schema>-<time> folder whose schema it reads, or run the newer version again.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The schema this build reads and writes. Raise it, and add a step to `migrate`, when a file in the folder changes shape.
pub const DATA_SCHEMA: u32 = 1;
/// How many backups are kept.
pub const BACKUPS: usize = 5;
const MARKER: &str = "data-version.json";
/// Everything that holds this computer's choices. The device credential is in Credential Manager, never in a file.
const FILES: [&str; 8] =
    ["settings.json", "device.json", "connection.json", "emergency-lock", "power.json", "terminal.json", "transfer.json", "host-level.json"];

#[derive(Debug, PartialEq)]
pub enum DataError {
    /// The folder was written by a newer Remote.
    Newer { stored: u32 },
    /// The marker exists but can't be read.
    Unreadable(String),
    /// The backup or migration failed. Nothing was migrated.
    Io(String),
}

impl DataError {
    /// What the startup dialog says.
    pub fn message(&self, dir: &Path) -> String {
        match self {
            Self::Newer { stored } => format!(
                "Remote Host's settings were saved by a newer version of Remote Host (data version {stored}; this version reads up to \
                 {DATA_SCHEMA}). To keep them safe, this version won't start.\n\nInstall the newer version again, or restore \
                 the backup in {} that was made before the upgrade.",
                dir.join("backups").display()
            ),
            Self::Unreadable(why) => format!(
                "Remote Host can't read {} ({why}), so it won't start, to keep your settings safe.\n\nRestore the settings folder \
                 from a backup in {}, or install the newest version of Remote Host.",
                dir.join(MARKER).display(),
                dir.join("backups").display()
            ),
            Self::Io(why) => format!("Remote Host couldn't back up its settings before updating them ({why}), so it won't start. Check that {} is writable.", dir.display()),
        }
    }
}

/// The schema recorded in the folder: None for a fresh folder, Some(0) for files from before the marker.
fn stored(dir: &Path) -> Result<Option<u32>, DataError> {
    match fs::read(dir.join(MARKER)) {
        Ok(bytes) => {
            let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| DataError::Unreadable("damaged".into()))?;
            let schema = value.get("schema").and_then(|s| s.as_u64()).and_then(|s| u32::try_from(s).ok());
            schema.map(Some).ok_or_else(|| DataError::Unreadable("no schema".into()))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(FILES.iter().any(|f| dir.join(f).exists()).then_some(0)),
        Err(e) => Err(DataError::Unreadable(e.to_string())),
    }
}

fn write_marker(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!("{MARKER}.tmp"));
    fs::write(&temp, format!("{{\"schema\":{DATA_SCHEMA}}}\n"))?;
    fs::rename(temp, dir.join(MARKER))
}

/// Whether an entry is a symbolic link or another reparse point (a junction, a mount point). A backup never goes
/// through one, in what it reads or where it writes.
fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

/// A real folder, not a link to one somewhere else.
fn plain_dir(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if is_link(&meta) || !meta.is_dir() {
        return Err(io::Error::other(format!("{} is a link or not a folder", path.display())));
    }
    Ok(())
}

/// connection.json as it is kept in a backup: the dashboard address only. Earlier versions kept a shared host key
/// there (main.rs drops it from the live file), and a backup never preserves it. None when the file can't be read.
fn connection_for_backup(raw: &[u8]) -> Option<Vec<u8>> {
    let value: serde_json::Value = serde_json::from_slice(raw).ok()?;
    let origin = value.as_object()?.get("origin")?.as_str()?;
    serde_json::to_vec_pretty(&serde_json::json!({ "origin": origin })).ok()
}

/// Copies the settings and opt-in files to backups\<schema>-<stamp>\ and keeps the newest BACKUPS. The backups stay
/// inside the settings folder: the folder, backups\ and the new backup must be real folders, not links or junctions,
/// and only plain files are copied, into files created new. connection.json loses obsolete key material on the way.
pub fn backup(dir: &Path, schema: u32, stamp: u64) -> io::Result<PathBuf> {
    plain_dir(dir)?;
    let root = dir.join("backups");
    match fs::symlink_metadata(&root) {
        Ok(_) => plain_dir(&root)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => fs::create_dir(&root)?,
        Err(e) => return Err(e),
    }
    let mut target = root.join(format!("{schema}-{stamp}"));
    let mut n = 1;
    while fs::symlink_metadata(&target).is_ok() {
        target = root.join(format!("{schema}-{stamp}-{n}"));
        n += 1;
    }
    fs::create_dir(&target)?;
    plain_dir(&target)?;
    if !fs::canonicalize(&target)?.starts_with(fs::canonicalize(dir)?) {
        return Err(io::Error::other(format!("{} is outside {}", target.display(), dir.display())));
    }
    for name in FILES.iter().chain([&MARKER]) {
        let from = dir.join(name);
        // Only plain files: a link is never followed out of the folder.
        let Ok(meta) = fs::symlink_metadata(&from) else { continue };
        if is_link(&meta) || !meta.is_file() {
            continue;
        }
        let mut bytes = fs::read(&from)?;
        if *name == "connection.json" {
            let Some(clean) = connection_for_backup(&bytes) else { continue };
            bytes = clean;
        }
        use std::io::Write;
        fs::OpenOptions::new().write(true).create_new(true).open(target.join(name))?.write_all(&bytes)?;
    }
    prune(&root);
    Ok(target)
}

/// Keeps the newest BACKUPS folders, ordered by schema, then time.
fn prune(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else { return };
    let mut found: Vec<((u32, u64, u32), PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let mut parts = name.split('-');
            let key = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next().map_or(Some(0), |n| n.parse().ok())?);
            Some((key, e.path()))
        })
        .collect();
    found.sort_by_key(|(key, _)| *key);
    let extra = found.len().saturating_sub(BACKUPS);
    for (_, path) in found.into_iter().take(extra) {
        let _ = fs::remove_dir_all(path);
    }
}

/// Moves the files from schema `from` to DATA_SCHEMA. Schema 0 to 1 only adds the marker.
fn migrate(_dir: &Path, from: u32) -> io::Result<()> {
    for step in from..DATA_SCHEMA {
        #[allow(clippy::match_single_binding)]
        match step {
            // 0 → 1: only the marker is new. Each later schema adds its step here.
            _ => {}
        }
    }
    Ok(())
}

/// Checks the folder at startup, backing up and migrating older data. Errors mean Remote must not run.
pub fn prepare(dir: &Path) -> Result<(), DataError> {
    prepare_at(dir, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64)
}

fn prepare_at(dir: &Path, stamp: u64) -> Result<(), DataError> {
    let io = |e: io::Error| DataError::Io(e.to_string());
    match stored(dir)? {
        None => write_marker(dir).map_err(io),
        Some(s) if s > DATA_SCHEMA => Err(DataError::Newer { stored: s }),
        Some(s) if s == DATA_SCHEMA => Ok(()),
        Some(s) => {
            backup(dir, s, stamp).map_err(io)?;
            migrate(dir, s).map_err(io)?;
            write_marker(dir).map_err(io)
        }
    }
}

/// Shows why Remote won't start, then exits. Called before any window or connection exists.
pub fn refuse(dir: &Path, error: &DataError) -> ! {
    let text = error.message(dir);
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (text, title) = (wide(&text), wide(&format!("{} can't start", crate::channel::display_name())));
        // SAFETY: NUL-terminated strings that outlive the call, and no owner window.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
    }
    #[cfg(not(windows))]
    eprintln!("{text}");
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_folder_gets_the_marker_without_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        prepare_at(dir.path(), 1).unwrap();
        assert_eq!(stored(dir.path()), Ok(Some(DATA_SCHEMA)));
        assert!(!dir.path().join("backups").exists());
    }

    #[test]
    fn newer_data_is_refused_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(MARKER), format!("{{\"schema\":{}}}", DATA_SCHEMA + 1)).unwrap();
        fs::write(dir.path().join("settings.json"), "{\"future\":true}").unwrap();
        assert_eq!(prepare_at(dir.path(), 1), Err(DataError::Newer { stored: DATA_SCHEMA + 1 }));
        assert_eq!(fs::read_to_string(dir.path().join("settings.json")).unwrap(), "{\"future\":true}");
        assert!(!dir.path().join("backups").exists());
        assert!(DataError::Newer { stored: 9 }.message(dir.path()).contains("newer version"));
    }

    #[test]
    fn a_damaged_marker_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(MARKER), "not json").unwrap();
        assert!(matches!(prepare_at(dir.path(), 1), Err(DataError::Unreadable(_))));
        fs::write(dir.path().join(MARKER), "{\"schema\":-1}").unwrap();
        assert!(matches!(prepare_at(dir.path(), 1), Err(DataError::Unreadable(_))));
    }

    #[test]
    fn older_data_is_backed_up_before_it_is_migrated() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("settings.json"), "{\"keepInTray\":false}").unwrap();
        fs::write(dir.path().join("device.json"), "{}").unwrap();
        fs::write(dir.path().join("unrelated.txt"), "x").unwrap();
        prepare_at(dir.path(), 42).unwrap();
        let backup = dir.path().join("backups").join("0-42");
        assert_eq!(fs::read_to_string(backup.join("settings.json")).unwrap(), "{\"keepInTray\":false}");
        assert!(backup.join("device.json").exists() && !backup.join("unrelated.txt").exists());
        assert_eq!(stored(dir.path()), Ok(Some(DATA_SCHEMA)));
        // Up to date now: the next start takes no backup.
        prepare_at(dir.path(), 43).unwrap();
        assert_eq!(fs::read_dir(dir.path().join("backups")).unwrap().count(), 1);
    }

    #[test]
    fn a_backup_drops_the_legacy_connection_key() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("connection.json"), "{\"origin\":\"https://remote.example\",\"key\":\"c2VjcmV0\"}").unwrap();
        let made = backup(dir.path(), 0, 1).unwrap();
        let copied = fs::read_to_string(made.join("connection.json")).unwrap();
        assert!(!copied.contains("key") && !copied.contains("c2VjcmV0"), "{copied}");
        assert_eq!(serde_json::from_str::<serde_json::Value>(&copied).unwrap()["origin"], "https://remote.example");
        // An unreadable one isn't copied at all.
        fs::write(dir.path().join("connection.json"), "{\"key\":\"c2VjcmV0\"").unwrap();
        assert!(!backup(dir.path(), 0, 2).unwrap().join("connection.json").exists());
    }

    /// A junction, which Windows lets any user make.
    #[cfg(windows)]
    fn junction(link: &Path, target: &Path) {
        let status = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(link).arg(target)
            .stdout(std::process::Stdio::null()).status().unwrap();
        assert!(status.success());
    }

    #[cfg(windows)]
    #[test]
    fn backups_never_go_through_a_junction() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("settings.json"), "{}").unwrap();
        // backups\ points elsewhere: refused, and nothing is written there.
        junction(&dir.path().join("backups"), outside.path());
        assert!(backup(dir.path(), 0, 1).is_err());
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
        assert!(matches!(prepare_at(dir.path(), 1), Err(DataError::Io(_))), "Remote doesn't migrate without a backup");
        fs::remove_dir(dir.path().join("backups")).unwrap();
        // The settings folder itself is a junction: refused too.
        let link = outside.path().join("link");
        junction(&link, dir.path());
        assert!(backup(&link, 0, 2).is_err());
        assert!(!dir.path().join("backups").exists());
        // A source entry that is a junction is skipped, not followed.
        fs::create_dir(outside.path().join("elsewhere")).unwrap();
        junction(&dir.path().join("power.json"), &outside.path().join("elsewhere"));
        let made = backup(dir.path(), 0, 3).unwrap();
        assert!(made.join("settings.json").exists() && !made.join("power.json").exists());
        assert!(made.starts_with(dir.path().join("backups")));
    }

    #[test]
    fn only_the_newest_backups_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("settings.json"), "{}").unwrap();
        for stamp in [5, 1, 9, 3, 7, 2, 8] {
            backup(dir.path(), 0, stamp).unwrap();
        }
        backup(dir.path(), 0, 9).unwrap();
        let mut left: Vec<String> = fs::read_dir(dir.path().join("backups")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["0-5", "0-7", "0-8", "0-9", "0-9-1"]);
    }
}
