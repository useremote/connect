//! Adds this command's folder to the signed-in user's PATH, and takes it out again. The installer and uninstaller run it
//! (installer-hooks.nsh, installer.nsi), because NSIS strings are too short for a long PATH.
//!
//! PATH holds other programs' entries, so anything unexpected leaves it alone: a value that can't be read, isn't text or
//! would become too long. Everything else in it stays byte for byte, and so does its registry type.
use std::{io, os::windows::ffi::OsStrExt, path::Path, ptr::null_mut};

use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS},
    System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW,
    },
    UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE},
};

/// The longest an environment variable can be, in characters.
const MAX: usize = 32_767;
const SEPARATOR: u16 = b';' as u16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Add,
    Remove,
}

/// What to do with the saved value.
#[derive(Debug, PartialEq, Eq)]
pub enum Edit {
    Nothing,
    Write(Vec<u16>),
    /// Our entry was the only one. An empty PATH is never written.
    Delete,
}

/// `path` with `dir` added at its end or taken out. `path` has no terminator; None when there is no value.
pub fn edit(path: Option<&[u16]>, dir: &[u16], change: Change) -> Result<Edit, &'static str> {
    if dir.is_empty() || dir.iter().any(|&c| c == 0 || c == SEPARATOR || c == u16::from(b'%') || c == u16::from(b'"')) {
        return Err("this folder's name can't be on PATH");
    }
    let path = path.unwrap_or_default();
    if path.contains(&0) {
        return Err("PATH isn't plain text");
    }
    let ours = |entry: &[u16]| same(entry, dir);
    let present = path.split(|&c| c == SEPARATOR).any(ours);
    match change {
        Change::Add if present => Ok(Edit::Nothing),
        Change::Add => {
            let mut next = path.to_vec();
            if next.last().is_some_and(|&c| c != SEPARATOR) {
                next.push(SEPARATOR);
            }
            next.extend_from_slice(dir);
            if next.len() >= MAX { Err("PATH is too long to add to") } else { Ok(Edit::Write(next)) }
        }
        Change::Remove if !present => Ok(Edit::Nothing),
        Change::Remove => {
            let kept: Vec<&[u16]> = path.split(|&c| c == SEPARATOR).filter(|entry| !ours(entry)).collect();
            let next = kept.join(&SEPARATOR);
            Ok(if next.is_empty() { Edit::Delete } else { Edit::Write(next) })
        }
    }
}

/// The same folder as Windows compares names: any case, with or without a backslash at the end.
fn same(entry: &[u16], dir: &[u16]) -> bool {
    let fold = |s: &[u16]| String::from_utf16(s).ok().map(|s| s.trim_end_matches('\\').to_lowercase());
    entry == dir || fold(entry).is_some_and(|e| fold(dir) == Some(e))
}

/// Changes the signed-in user's PATH and tells running programs. True when something changed.
pub fn apply(dir: &Path, change: Change) -> io::Result<bool> {
    let changed = with_key(HKEY_CURRENT_USER, "Environment", |key| edit_value(key, dir, change))?;
    if changed {
        announce();
    }
    Ok(changed)
}

fn with_key<T>(root: HKEY, name: &str, f: impl FnOnce(HKEY) -> io::Result<T>) -> io::Result<T> {
    let name = crate::wide(name);
    let mut key = null_mut();
    // SAFETY: the name ends with a null, and the key is closed once, after its last use.
    unsafe {
        check(RegOpenKeyExW(root, name.as_ptr(), 0, KEY_QUERY_VALUE | KEY_SET_VALUE, &mut key))?;
        let result = f(key);
        RegCloseKey(key);
        result
    }
}

fn check(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS { Ok(()) } else { Err(io::Error::from_raw_os_error(code as i32)) }
}

/// Edits the `Path` value of `key`.
fn edit_value(key: HKEY, dir: &Path, change: Change) -> io::Result<bool> {
    let dir: Vec<u16> = dir.as_os_str().encode_wide().collect();
    let saved = read(key)?;
    let (kind, path) = match &saved {
        Some((kind, path)) => (*kind, Some(path.as_slice())),
        None => (REG_EXPAND_SZ, None),
    };
    let next = edit(path, &dir, change).map_err(io::Error::other)?;
    let name = crate::wide("Path");
    match next {
        Edit::Nothing => return Ok(false),
        Edit::Write(mut text) => {
            text.push(0);
            // SAFETY: the data is readable for the length given, in bytes, and ends with a null.
            check(unsafe { RegSetValueExW(key, name.as_ptr(), 0, kind, text.as_ptr().cast(), (text.len() * 2) as u32) })?;
        }
        // SAFETY: the name ends with a null.
        Edit::Delete => check(unsafe { RegDeleteValueW(key, name.as_ptr()) })?,
    }
    Ok(true)
}

/// The value's type and text without its terminator, unexpanded. None when there is no value; an error for anything that
/// can't be read whole as text.
fn read(key: HKEY) -> io::Result<Option<(u32, Vec<u16>)>> {
    let name = crate::wide("Path");
    let mut buffer = vec![0u16; 4096];
    loop {
        let (mut kind, mut bytes) = (0, (buffer.len() * 2) as u32);
        // SAFETY: the buffer holds as many bytes as passed.
        match unsafe { RegQueryValueExW(key, name.as_ptr(), null_mut(), &mut kind, buffer.as_mut_ptr().cast(), &mut bytes) } {
            ERROR_SUCCESS if (kind == REG_SZ || kind == REG_EXPAND_SZ) && bytes % 2 == 0 => {
                buffer.truncate(bytes as usize / 2);
                while buffer.last() == Some(&0) {
                    buffer.pop();
                }
                return Ok(Some((kind, buffer)));
            }
            ERROR_SUCCESS => return Err(io::Error::other("PATH isn't plain text")),
            ERROR_FILE_NOT_FOUND => return Ok(None),
            // Longer than the buffer, or it grew since the last try.
            ERROR_MORE_DATA if buffer.len() < 1 << 20 => buffer = vec![0; buffer.len().max(bytes as usize / 2 + 1) * 2],
            code => return Err(io::Error::from_raw_os_error(code as i32)),
        }
    }
}

/// Tells running programs, so terminals opened from now on have the new PATH.
fn announce() {
    let area = crate::wide("Environment");
    // SAFETY: the text lives through the call, which waits at most a second for each window.
    unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, area.as_ptr() as isize, SMTO_ABORTIFHUNG, 1000, null_mut()) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::{KEY_ALL_ACCESS, REG_BINARY, REG_PROCESS_APPKEY, RegLoadAppKeyW};

    const DIR: &str = r"C:\Users\Ada\AppData\Local\Remote\bin";

    fn text(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn run(path: &str, change: Change) -> String {
        match edit(Some(&text(path)), &text(DIR), change).unwrap() {
            Edit::Write(next) => String::from_utf16(&next).unwrap(),
            Edit::Nothing => "nothing".into(),
            Edit::Delete => "delete".into(),
        }
    }

    #[test]
    fn adds_one_entry_at_the_end_and_keeps_the_rest() {
        let odd = r#"%USERPROFILE%\bin;;C:\a b\;"C:\q";relative"#;
        assert_eq!(run(odd, Change::Add), format!("{odd};{DIR}"));
        assert_eq!(run(r"C:\a;", Change::Add), format!(r"C:\a;{DIR}"));
        assert_eq!(run("", Change::Add), DIR);
        assert_eq!(edit(None, &text(DIR), Change::Add).unwrap(), Edit::Write(text(DIR)));
        for path in [DIR.to_string(), format!(r"C:\a;{DIR}\;C:\b"), format!(r"{};C:\a", DIR.to_uppercase())] {
            assert_eq!(run(&path, Change::Add), "nothing", "{path}");
        }
        // A longer folder that starts the same is another folder.
        assert_eq!(run(&format!("{DIR}2"), Change::Add), format!("{DIR}2;{DIR}"));
    }

    #[test]
    fn removes_exactly_that_entry() {
        let odd = r#"%USERPROFILE%\bin;;C:\a b\;"C:\q";relative"#;
        assert_eq!(run(&format!("{odd};{DIR}"), Change::Remove), odd);
        assert_eq!(run(&format!(r"C:\a;{DIR};C:\b;"), Change::Remove), r"C:\a;C:\b;");
        assert_eq!(run(&format!(r"{DIR}\;C:\b;{DIR}"), Change::Remove), r"C:\b");
        assert_eq!(run(DIR, Change::Remove), "delete", "an empty PATH is never written");
        for path in ["", r"C:\a", &format!("{DIR}2"), &format!(r"{DIR}\sub")] {
            assert_eq!(run(path, Change::Remove), "nothing", "{path}");
        }
    }

    #[test]
    fn leaves_alone_what_it_cannot_change_safely() {
        let long = "x".repeat(MAX - DIR.len() - 1);
        assert!(edit(Some(&text(&long)), &text(DIR), Change::Add).is_err(), "too long");
        assert!(edit(Some(&text(&long[1..])), &text(DIR), Change::Add).is_ok());
        assert!(edit(Some(&text("C:\\a\0C:\\b")), &text(DIR), Change::Add).is_err());
        for dir in ["", r"C:\a;b", r"C:\%a%", "C:\\\"a"] {
            assert!(edit(None, &text(dir), Change::Add).is_err(), "{dir}");
        }
        // Text that isn't valid UTF-16 stays as it is.
        let mut broken = vec![0xD800, u16::from(b';')];
        assert_eq!(edit(Some(&broken), &text(DIR), Change::Remove).unwrap(), Edit::Nothing);
        let Edit::Write(next) = edit(Some(&broken), &text(DIR), Change::Add).unwrap() else { panic!() };
        broken.extend(text(DIR));
        assert_eq!(next, broken);
    }

    /// A registry of its own in a temporary file. This computer's is never opened.
    fn hive(f: impl FnOnce(HKEY)) {
        let dir = tempfile::tempdir().unwrap();
        let file = crate::wide(dir.path().join("hive").to_str().unwrap());
        let mut key = null_mut();
        // SAFETY: the path ends with a null and the key is closed once.
        unsafe {
            check(RegLoadAppKeyW(file.as_ptr(), &mut key, KEY_ALL_ACCESS, REG_PROCESS_APPKEY, 0)).unwrap();
            f(key);
            RegCloseKey(key);
        }
    }

    fn set(key: HKEY, kind: u32, data: &[u8]) {
        let name = crate::wide("Path");
        // SAFETY: the data is readable for its length.
        check(unsafe { RegSetValueExW(key, name.as_ptr(), 0, kind, data.as_ptr(), data.len() as u32) }).unwrap();
    }

    fn bytes(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn the_registry_value_keeps_its_type_and_text() {
        hive(|key| {
            let dir = Path::new(DIR);
            // Longer than the first buffer.
            let long = format!(r"%SystemRoot%\x;{}", vec![r"C:\folder"; 1500].join(";"));
            for kind in [REG_SZ, REG_EXPAND_SZ] {
                for ending in ["", "\0"] {
                    set(key, kind, &bytes(&format!("{long}{ending}")));
                    assert!(edit_value(key, dir, Change::Add).unwrap());
                    assert_eq!(read(key).unwrap(), Some((kind, text(&format!("{long};{DIR}")))));
                    assert!(!edit_value(key, dir, Change::Add).unwrap(), "once");
                    assert!(edit_value(key, dir, Change::Remove).unwrap());
                    assert_eq!(read(key).unwrap(), Some((kind, text(&long))));
                }
            }
        });
    }

    #[test]
    fn a_missing_value_comes_and_goes_and_an_odd_one_stays() {
        hive(|key| {
            let dir = Path::new(DIR);
            assert!(!edit_value(key, dir, Change::Remove).unwrap());
            assert!(edit_value(key, dir, Change::Add).unwrap());
            assert_eq!(read(key).unwrap(), Some((REG_EXPAND_SZ, text(DIR))));
            assert!(edit_value(key, dir, Change::Remove).unwrap());
            assert_eq!(read(key).unwrap(), None);
            for (kind, data) in [(REG_BINARY, vec![1, 2]), (REG_SZ, vec![65, 0, 66])] {
                set(key, kind, &data);
                assert!(edit_value(key, dir, Change::Add).is_err());
                assert!(edit_value(key, dir, Change::Remove).is_err());
            }
        });
    }
}
