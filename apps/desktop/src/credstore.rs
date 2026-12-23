//! This computer's device credential for one dashboard.
//! On Windows it lives in Credential Manager, which encrypts it for the signed-in user (DPAPI).
//! Each dashboard address has its own entry, so switching dashboards never mixes credentials.

use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceCredential {
    pub device_id: String,
    pub credential: String,
}

impl DeviceCredential {
    /// The shapes the dashboard issues: a 32-character hex id and a 43-character base64url secret.
    pub fn valid(&self) -> bool {
        self.device_id.len() == 32
            && self.device_id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && self.credential.len() == 43
            && self.credential.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    }
}

/// Debug test runs (REMOTE_TEST_DIR) use their own entries, so they never replace a real pairing. Release builds
/// ignore the variable, as they do for the config folder.
fn target(origin: &str) -> String {
    let test = cfg!(debug_assertions) && std::env::var_os("REMOTE_TEST_DIR").is_some();
    let kind = if test { "Remote host test" } else { "Remote host" };
    format!("{kind}/{origin}")
}

pub fn load(origin: &str) -> Option<DeviceCredential> {
    let bytes = imp::read(&target(origin))?;
    serde_json::from_slice::<DeviceCredential>(&bytes).ok().filter(DeviceCredential::valid)
}

pub fn save(origin: &str, credential: &DeviceCredential) -> Result<(), String> {
    let bytes = serde_json::to_vec(credential).map_err(|e| e.to_string())?;
    imp::write(&target(origin), &bytes)
}

pub fn delete(origin: &str) -> bool {
    imp::delete(&target(origin))
}

fn revocation_target(id: &str) -> String {
    format!("{}/revocation/{id}", target(""))
}

pub fn save_revocation(id: &str, key: &[u8]) -> Result<(), String> {
    imp::write(&revocation_target(id), key)
}

pub fn load_revocation(id: &str) -> Option<[u8; 32]> {
    imp::read(&revocation_target(id))?.try_into().ok()
}

pub fn delete_revocation(id: &str) -> bool {
    imp::delete(&revocation_target(id))
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn read(target: &str) -> Option<Vec<u8>> {
        let name = wide(target);
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: name is NUL-terminated; on success `found` points to a block CredFree releases.
        unsafe {
            if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 || found.is_null() {
                return None;
            }
            let c = &*found;
            let bytes = (!c.CredentialBlob.is_null() && c.CredentialBlobSize > 0)
                .then(|| std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec());
            CredFree(found as *const _);
            bytes
        }
    }

    pub fn write(target: &str, blob: &[u8]) -> Result<(), String> {
        let mut name = wide(target);
        let mut user = wide("Remote");
        let mut data = blob.to_vec();
        // SAFETY: every pointer refers to a live buffer for the duration of the call.
        let ok = unsafe {
            let mut c: CREDENTIALW = std::mem::zeroed();
            c.Type = CRED_TYPE_GENERIC;
            c.TargetName = name.as_mut_ptr();
            c.UserName = user.as_mut_ptr();
            c.CredentialBlobSize = data.len() as u32;
            c.CredentialBlob = data.as_mut_ptr();
            c.Persist = CRED_PERSIST_LOCAL_MACHINE;
            CredWriteW(&c, 0)
        };
        data.fill(0);
        if ok == 0 { Err("Windows could not save the device credential.".into()) } else { Ok(()) }
    }

    pub fn delete(target: &str) -> bool {
        use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
        let name = wide(target);
        // SAFETY: name is NUL-terminated.
        unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) != 0 || GetLastError() == ERROR_NOT_FOUND }
    }
}

/// Other platforms keep it in a file only this user can read, in the app's config folder.
#[cfg(not(windows))]
mod imp {
    use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::PathBuf};

    fn path(target: &str) -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        let name: String = target.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        Some(base.join("dev.remote.host").join(name + ".cred"))
    }

    pub fn read(target: &str) -> Option<Vec<u8>> {
        fs::read(path(target)?).ok()
    }

    pub fn write(target: &str, blob: &[u8]) -> Result<(), String> {
        let path = path(target).ok_or("No config folder.")?;
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path).map_err(|e| e.to_string())?;
        f.write_all(blob).map_err(|e| e.to_string())
    }

    pub fn delete(target: &str) -> bool {
        let Some(p) = path(target) else { return false };
        match fs::remove_file(p) {
            Ok(()) => true,
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        }
    }
}
