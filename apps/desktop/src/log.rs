//! A small log of what happened here, for Copy report: remote-host.log in the settings folder's logs folder, and the
//! file before it. Every line is redacted (redact.rs) before it is written, so nothing private is on the disk.
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

/// When the file is this large, it becomes the older one and a new one starts.
const MAX: u64 = 128 * 1024;
const NAME: &str = "remote-host.log";
const OLDER: &str = "remote-host.1.log";
static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Starts logging into `dir`\logs, and logs a crash of this program too.
pub fn init(dir: &Path) {
    let dir = dir.join("logs");
    if fs::create_dir_all(&dir).is_err() { return; }
    *DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        line(&format!("internal error: {info}").replace('\n', " "));
        before(info);
    }));
}

/// Adds one line. A log that can't be written is not an error anywhere.
pub fn line(text: &str) {
    if let Some(dir) = DIR.lock().unwrap_or_else(|e| e.into_inner()).as_deref() { write(dir, text); }
}

fn write(dir: &Path, text: &str) {
    let text: String = crate::redact::redact(text).chars().map(|c| if c.is_control() { ' ' } else { c }).take(400).collect();
    let file = dir.join(NAME);
    if fs::metadata(&file).is_ok_and(|m| m.len() >= MAX) {
        let _ = fs::rename(&file, dir.join(OLDER));
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(file) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let _ = writeln!(file, "{} {text}", stamp(now));
    }
}

/// The newest `count` lines, oldest first.
pub fn recent(count: usize) -> Vec<String> {
    DIR.lock().unwrap_or_else(|e| e.into_inner()).as_deref().map(|dir| read(dir, count)).unwrap_or_default()
}

fn read(dir: &Path, count: usize) -> Vec<String> {
    let mut lines: Vec<String> = [OLDER, NAME].iter().filter_map(|name| fs::read_to_string(dir.join(name)).ok())
        .flat_map(|text| text.lines().map(str::to_owned).collect::<Vec<_>>()).collect();
    lines.split_off(lines.len().saturating_sub(count))
}

/// Seconds since 1970 as "2026-12-22 05:37:12", in UTC.
fn stamp(seconds: u64) -> String {
    // Days to a date, with the year starting in March so a leap day comes last.
    let days = seconds / 86400 + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let (d, m) = (of_year - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    let y = year + era * 400 + u64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", seconds / 3600 % 24, seconds / 60 % 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_redacted_and_the_file_rotates() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "Nothing answers at https://private.example.com:8443\nsecond");
        let lines = read(dir.path(), 10);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].ends_with(" Nothing answers at <address> second"), "{lines:?}");
        fs::write(dir.path().join(NAME), "x\n".repeat(MAX as usize / 2)).unwrap();
        write(dir.path(), "after");
        assert!(fs::metadata(dir.path().join(NAME)).unwrap().len() < 100 && dir.path().join(OLDER).exists());
        let lines = read(dir.path(), 3);
        assert_eq!((lines.len(), lines[0].as_str()), (3, "x"));
        assert!(lines[2].ends_with(" after"));
    }

    #[test]
    fn stamps_read_as_utc() {
        assert_eq!(stamp(0), "1970-01-01 00:00:00");
        assert_eq!(stamp(951_782_400), "2000-02-29 00:00:00");
        assert_eq!(stamp(1_798_004_232), "2026-12-23 05:37:12");
    }
}
