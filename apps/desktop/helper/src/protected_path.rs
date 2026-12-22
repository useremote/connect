//! Handle-based verification of the helper's directory and fixed file names under Program Files.

use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::{addr_of, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_SUCCESS, INVALID_HANDLE_VALUE, LocalFree},
    Security::{
        ACCESS_ALLOWED_ACE,
        Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
            SE_FILE_OBJECT,
        },
        DACL_SECURITY_INFORMATION, GetAce, GetSecurityDescriptorControl, IsWellKnownSid,
        OWNER_SECURITY_INFORMATION, PSID, SE_DACL_PROTECTED, SECURITY_ATTRIBUTES,
        WinBuiltinAdministratorsSid, WinLocalSystemSid,
    },
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CREATE_NEW, CreateDirectoryW, CreateFileW, FILE_ALL_ACCESS,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ, FILE_TYPE_DISK, GetFileInformationByHandle, GetFileType, OPEN_EXISTING,
        READ_CONTROL,
    },
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath},
};

pub const DIRECTORY_NAME: &str = "Remote UAC Helper";
const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;

#[derive(Clone, Copy)]
pub enum Name {
    Executable,
    Enrollment,
}

impl Name {
    fn as_str(self) -> &'static str {
        match self {
            Self::Executable => "remote-uac-helper.exe",
            Self::Enrollment => "enrollment.bin",
        }
    }
}

pub struct ProtectedDir {
    path: PathBuf,
    // Keep the directory handle, without delete sharing, for the lifetime of the opened directory.
    _directory: OwnedHandle,
}

impl ProtectedDir {
    pub fn destination() -> io::Result<PathBuf> {
        Ok(program_files()?.join(DIRECTORY_NAME))
    }

    /// Creates the directory with its restricted DACL from the first instant. An existing
    /// directory is refused; callers must verify an existing installation separately.
    pub fn create() -> io::Result<Self> {
        let parent = program_files()?;
        let _parent = open_plain(&parent, true)?;
        let path = parent.join(DIRECTORY_NAME);
        let encoded = wide(path.as_os_str());
        with_private_acl(|attributes| {
            // SAFETY: the path and the security attributes are valid for the whole call.
            if unsafe { CreateDirectoryW(encoded.as_ptr(), attributes) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        })?;
        Self::open()
    }

    pub fn open() -> io::Result<Self> {
        let parent = program_files()?;
        let path = parent.join(DIRECTORY_NAME);
        // Reject a Program Files junction too. The machine-owned known-folder location is the
        // trust boundary; no path or environment override from the relay enters this call.
        let _parent = open_plain(&parent, true)?;
        let directory = open_plain(&path, true)?;
        verify_acl(&directory)?;
        Ok(Self {
            path,
            _directory: directory,
        })
    }

    pub fn read(&self, name: Name) -> io::Result<File> {
        let file = open_plain(&self.path.join(name.as_str()), false)?;
        verify_acl(&file)?;
        Ok(File::from(file))
    }

    /// Creates a new file directly with the final ACL, under the still-open verified directory.
    pub fn create_file(&self, name: Name) -> io::Result<File> {
        let encoded = wide(self.path.join(name.as_str()).as_os_str());
        with_private_acl(|attributes| {
            // SAFETY: the path and descriptor are valid, and ownership transfers only on success.
            let file = unsafe {
                let raw = CreateFileW(
                    encoded.as_ptr(),
                    FILE_GENERIC_READ | FILE_GENERIC_WRITE,
                    0,
                    attributes,
                    CREATE_NEW,
                    FILE_FLAG_OPEN_REPARSE_POINT,
                    null_mut(),
                );
                if raw == INVALID_HANDLE_VALUE {
                    return Err(io::Error::last_os_error());
                }
                OwnedHandle::from_raw_handle(raw)
            };
            verify_plain(&file, false)?;
            verify_acl(&file)?;
            Ok(File::from(file))
        })
    }

    pub fn path(&self, name: Name) -> PathBuf {
        self.path.join(name.as_str())
    }

    /// Uninstallation verifies both entries before deleting either one. This never walks or
    /// recursively removes a directory. Unknown or untrusted entries make deletion fail closed.
    pub fn remove(self) -> io::Result<()> {
        let entries: Vec<_> = [Name::Enrollment, Name::Executable]
            .into_iter()
            .map(|name| match self.read(name) {
                Ok(_) => Ok(Some(self.path(name))),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error),
            })
            .collect::<io::Result<_>>()?;
        if fs::read_dir(&self.path)?.count() != entries.iter().flatten().count() {
            return Err(unsafe_path());
        }
        for entry in entries.into_iter().flatten() {
            fs::remove_file(entry)?;
        }
        let path = self.path.clone();
        drop(self);
        fs::remove_dir(path)
    }
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(Some(0)).collect()
}

fn with_private_acl<T>(
    create: impl FnOnce(&SECURITY_ATTRIBUTES) -> io::Result<T>,
) -> io::Result<T> {
    let sddl = wide(OsStr::new("O:BAG:SYD:P(A;;FA;;;SY)(A;;FA;;;BA)"));
    let mut descriptor = null_mut();
    // SAFETY: Windows allocates the descriptor and the closure borrows it only during creation.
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
        let result = create(&attributes);
        LocalFree(descriptor);
        result
    }
}

fn program_files() -> io::Result<PathBuf> {
    let mut raw = null_mut();
    // SAFETY: this known-folder id and out parameter are valid. Windows allocates a NUL-terminated
    // path and always uses CoTaskMemFree to release it.
    unsafe {
        let result = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, null_mut(), &mut raw);
        if result < 0 || raw.is_null() {
            CoTaskMemFree(raw.cast());
            return Err(io::Error::other("cannot resolve Program Files"));
        }
        let len = (0..).take_while(|&i| *raw.add(i) != 0).count();
        let path = PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, len)));
        CoTaskMemFree(raw.cast());
        Ok(path)
    }
}

fn open_plain(path: &Path, directory: bool) -> io::Result<OwnedHandle> {
    let path = wide(path.as_os_str());
    let access = if directory {
        READ_CONTROL | FILE_READ_ATTRIBUTES
    } else {
        FILE_GENERIC_READ
    };
    // SAFETY: the path is NUL terminated. OPEN_REPARSE_POINT opens a link itself, so the handle
    // check below detects it before any data is read. No write or delete sharing is requested.
    let handle = unsafe {
        let raw = CreateFileW(
            path.as_ptr(),
            access,
            FILE_SHARE_READ,
            null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
            null_mut(),
        );
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(raw)
    };
    verify_plain(&handle, directory)?;
    Ok(handle)
}

fn verify_plain(handle: &OwnedHandle, directory: bool) -> io::Result<()> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is valid and the out buffer has exactly the required size.
    unsafe {
        if GetFileType(handle.as_raw_handle()) != FILE_TYPE_DISK {
            return Err(unsafe_path());
        }
        if GetFileInformationByHandle(handle.as_raw_handle(), &mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
        || (!directory && info.nNumberOfLinks != 1)
    {
        return Err(unsafe_path());
    }
    Ok(())
}

fn unsafe_path() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "untrusted helper path or ACL",
    )
}

fn verify_acl(handle: &OwnedHandle) -> io::Result<()> {
    let mut owner = null_mut();
    let mut dacl = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: GetSecurityInfo allocates the descriptor. The owner SID, ACL and ACEs are borrowed
    // from it and used only before LocalFree. All access goes through the same file handle.
    unsafe {
        let status = GetSecurityInfo(
            handle.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor,
        );
        if status != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let mut control = 0;
        let mut revision = 0;
        let protected = GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) != 0
            && control & SE_DACL_PROTECTED != 0;
        let trusted = protected
            && trusted_sid(owner).is_some()
            && !dacl.is_null()
            && (*dacl).AceCount == 2
            && {
                let mut types = [None; 2];
                for (index, kind) in types.iter_mut().enumerate() {
                    let mut raw = null_mut();
                    if GetAce(dacl, index as u32, &mut raw) == 0 || raw.is_null() {
                        break;
                    }
                    let header = &*raw.cast::<windows_sys::Win32::Security::ACE_HEADER>();
                    if header.AceType != ACCESS_ALLOWED_ACE_TYPE
                        || header.AceFlags != 0
                        || (header.AceSize as usize) < size_of::<ACCESS_ALLOWED_ACE>()
                    {
                        break;
                    }
                    let ace = raw.cast::<ACCESS_ALLOWED_ACE>();
                    if (*ace).Mask != FILE_ALL_ACCESS {
                        break;
                    }
                    *kind = trusted_sid(addr_of!((*ace).SidStart).cast_mut().cast());
                }
                matches!(types, [Some(true), Some(false)] | [Some(false), Some(true)])
            };
        LocalFree(descriptor);
        if trusted { Ok(()) } else { Err(unsafe_path()) }
    }
}

unsafe fn trusted_sid(sid: PSID) -> Option<bool> {
    // SAFETY: the caller supplies a SID from the kernel's security descriptor, or null.
    unsafe {
        if sid.is_null() {
            None
        } else if IsWellKnownSid(sid, WinLocalSystemSid) != 0 {
            Some(true)
        } else if IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0 {
            Some(false)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rejects_files_with_multiple_names_and_a_directory_in_place_of_a_file() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("enrollment.bin");
        fs::write(&path, b"fake enrollment").unwrap();
        assert!(open_plain(&path, false).is_ok());
        assert!(open_plain(temp.path(), false).is_err());
        fs::hard_link(&path, temp.path().join("another-name.bin")).unwrap();
        assert_eq!(
            open_plain(&path, false).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn rejects_acl_on_an_ordinary_temporary_directory() {
        let temp = tempfile::tempdir().unwrap();
        let directory = open_plain(temp.path(), true).unwrap();
        assert_eq!(
            verify_acl(&directory).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }
}
