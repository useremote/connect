//! Driver configuration for a trusted installer only. No Tauri command calls this.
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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
