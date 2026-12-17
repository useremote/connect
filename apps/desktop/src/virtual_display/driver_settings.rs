//! Installer provisioning and bounded updates to an existing driver configuration.
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::Path,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{
        Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
            SE_FILE_OBJECT,
        },
        IsWellKnownSid, OWNER_SECURITY_INFORMATION, SECURITY_ATTRIBUTES,
        WinBuiltinAdministratorsSid, WinLocalSystemSid,
    },
    Storage::FileSystem::{
        CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
    },
};

const ACL: &str = "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)";

fn create_folder(path: &Path) -> io::Result<()> {
    let name: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let sddl: Vec<_> = ACL.encode_utf16().chain(Some(0)).collect();
    let mut descriptor = null_mut();
    // SAFETY: both strings are terminated. CreateDirectoryW copies the descriptor before we free it.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let created = CreateDirectoryW(name.as_ptr(), &attributes);
        let error = io::Error::last_os_error();
        LocalFree(descriptor);
        if created == 0 && error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error);
        }
    }
    Ok(())
}

fn trusted_folder(path: &Path) -> io::Result<File> {
    // Pin the directory against rename, deletion or reparse changes until the exclusive create finishes.
    let folder = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let metadata = folder.metadata()?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::other("Driver settings require a real directory"));
    }
    let mut descriptor = null_mut();
    let mut owner = null_mut();
    // SAFETY: the handle stays open and the owner SID belongs to the returned descriptor.
    unsafe {
        let result = GetSecurityInfo(
            folder.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        );
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result as i32));
        }
        let trusted = !owner.is_null()
            && (IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0
                || IsWellKnownSid(owner, WinLocalSystemSid) != 0);
        LocalFree(descriptor);
        if !trusted {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Untrusted driver settings owner",
            ));
        }
    }
    Ok(folder)
}

fn write_new(dir: &Path, xml: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir.join("vdd_settings.xml"))?;
    file.write_all(xml)?;
    file.sync_all()
}

/// The caller supplies a trusted system drive root. Existing settings are always left alone.
pub(super) fn provision(root: &Path, xml: &[u8]) -> Result<(), String> {
    let dir = root.join("VirtualDisplayDriver");
    create_folder(&dir).map_err(|e| format!("Cannot create the driver settings folder: {e}"))?;
    let _guard =
        trusted_folder(&dir).map_err(|e| format!("Skipping unsafe driver settings folder: {e}"))?;
    write_new(&dir, xml).map_err(|e| format!("Cannot create new driver settings: {e}"))
}

fn ensure_settings(dir: &Path) -> io::Result<()> {
    if dir.join("vdd_settings.xml").try_exists()? { return Ok(()); }
    let defaults = b"<vdd_settings><monitors><count>1</count></monitors><gpu><friendlyname>default</friendlyname></gpu><global><g_refresh_rate>60</g_refresh_rate><g_refresh_rate>120</g_refresh_rate><g_refresh_rate>144</g_refresh_rate></global><resolutions><resolution><width>1920</width><height>1080</height><refresh_rate>60</refresh_rate></resolution></resolutions></vdd_settings>";
    match write_new(dir, defaults) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}

#[test]
fn repair_empty_directory_without_replacing_settings() {
    let dir = tempfile::tempdir().unwrap();
    ensure_settings(dir.path()).unwrap();
    let file = dir.path().join("vdd_settings.xml");
    assert!(updated(&std::fs::read_to_string(&file).unwrap(), 2, &[]).is_ok());
    std::fs::write(&file, "custom").unwrap();
    ensure_settings(dir.path()).unwrap();
    assert_eq!(std::fs::read_to_string(file).unwrap(), "custom");
}

fn updated(xml: &str, count: usize, modes: &[super::Mode]) -> Result<String, String> {
    let invalid = "Unsupported virtual display settings.";
    if !(1..=super::layout::MAX).contains(&count) || !xml.contains("<vdd_settings>") || xml.contains("<!DOCTYPE") {
        return Err(invalid.into());
    }
    let mut next = xml.to_owned();
    let start = next.find("<count>").ok_or(invalid)? + 7;
    let end = start + next[start..].find("</count>").ok_or(invalid)?;
    let old = next[start..end].trim().parse::<usize>().map_err(|_| invalid)?;
    if old < count { next.replace_range(start..end, &count.to_string()); }
    for m in modes {
        let entry = format!("<resolution><width>{}</width><height>{}</height><refresh_rate>{}</refresh_rate></resolution>",m.width,m.height,m.hz);
        if !next.contains(&entry) {
            let end = next.find("</resolutions>").ok_or(invalid)?;
            next.insert_str(end, &entry);
        }
    }
    if next.len() > 262144 { return Err("Virtual display settings are full.".into()); }
    Ok(next)
}

pub(super) fn repair_missing() -> Result<File, String> {
    let dir = Path::new(r"C:\VirtualDisplayDriver");
    let guard = trusted_folder(dir).map_err(|_| "Reinstall the virtual display driver in Remote settings.")?;
    // Older installs left an empty, administrator-owned folder writable by interactive users.
    ensure_settings(dir).map_err(|_| "Reinstall the virtual display driver in Remote settings.")?;
    Ok(guard)
}

#[cfg(not(test))]
pub(super) fn configure(count: usize, modes: &[super::Mode]) -> Result<(), String> {
    use std::io::{Read, Seek};
    use std::os::windows::fs::OpenOptionsExt;
    let dir = Path::new(r"C:\VirtualDisplayDriver");
    let _guard = repair_missing()?;
    let mut file = OpenOptions::new().read(true).write(true).share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(dir.join("vdd_settings.xml"))
        .map_err(|_| "The host cannot write virtual display settings.")?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || metadata.len() > 262144 {
        return Err("Unsupported virtual display settings.".into());
    }
    let mut xml = String::new();
    file.read_to_string(&mut xml).map_err(|e| e.to_string())?;
    let next = updated(&xml, count, modes)?;
    let mut pipe = OpenOptions::new().write(true).open(r"\\.\pipe\MTTVirtualDisplayPipe")
        .map_err(|_| "The virtual display driver cannot reload. Restart the host.")?;
    let write = |file: &mut File, text: &str| -> io::Result<()> {
        file.rewind()?;
        file.write_all(text.as_bytes())?;
        file.set_len(text.len() as u64)?;
        file.sync_all()
    };
    let command: Vec<u8> = "RELOAD_DRIVER\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
    if let Err(e) = write(&mut file, &next) {
        let _ = write(&mut file, &xml);
        return Err(format!("Cannot save virtual displays: {e}"));
    }
    // The driver opens the file immediately, possibly without write sharing.
    drop(file);
    if let Err(e) = pipe.write_all(&command) {
        return Err(format!("Cannot reload virtual displays: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn grows_count_and_preserves_other_settings() {
        let xml = "<vdd_settings><monitors><count>1</count></monitors><gpu>keep</gpu><resolutions></resolutions></vdd_settings>";
        let mode = super::super::Mode { width: 1731, height: 901, hz: 87 };
        let next = updated(xml, 3, &[mode]).unwrap();
        assert!(next.contains("<count>3</count>") && next.contains("<gpu>keep</gpu>") && next.contains("<refresh_rate>87"));
        assert_eq!(updated(&next, 1, &[mode]).unwrap(), next);
        assert!(updated(xml, 65, &[]).is_err());
    }

    #[test]
    fn exclusive_creation_reports_collisions_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        write_new(dir.path(), b"original").unwrap();
        assert_eq!(
            write_new(dir.path(), b"replacement").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            fs::read(dir.path().join("vdd_settings.xml")).unwrap(),
            b"original"
        );
    }

    #[test]
    fn refuse_a_junction_even_when_its_target_is_empty() {
        use std::os::windows::process::CommandExt;
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let link = root.path().join("VirtualDisplayDriver");
        assert!(
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(outside.path())
                .creation_flags(0x08000000)
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(provision(root.path(), b"settings").is_err());
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
        fs::remove_dir(link).unwrap();
    }

    #[test]
    fn protected_creation_requires_admin_ownership() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("VirtualDisplayDriver");
        match create_folder(&dir) {
            Ok(()) => {
                trusted_folder(&dir).unwrap();
                provision(root.path(), b"settings").unwrap();
                assert!(provision(root.path(), b"other").is_err());
            }
            Err(e) => {
                // A normal user cannot assign Administrators as owner.
                assert!(matches!(e.raw_os_error(), Some(5 | 1307 | 1314)), "{e}");
                fs::create_dir(&dir).unwrap();
                assert!(provision(root.path(), b"settings").is_err());
                assert!(!dir.join("vdd_settings.xml").exists());
            }
        }
    }
}
