//! Whether this copy runs as administrator. Remote Host never asks for that: it runs from a folder the user can write to,
//! so anything started there with administrator rights could be replaced first. Someone may still start it that way.

/// Whether remote input reaches administrator windows, as the health report says (`adminInput`) and the permissions
/// follow (main.rs Host::policy). Only the helper provides it (uac.rs): installed in a folder that administrators alone
/// can write to, enrolled by the owner's code, and answering the dashboard now.
pub fn admin_input() -> bool {
    crate::uac::ready() && crate::uac::installed()
}

/// Whether this process has administrator rights, from its own token. Unknown counts as no.
#[cfg(windows)]
pub fn is_elevated() -> bool {
    use std::{ptr::null_mut, sync::OnceLock};
    use windows_sys::Win32::{Foundation::CloseHandle, Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation}, System::Threading::{GetCurrentProcess, OpenProcessToken}};
    static ELEVATED: OnceLock<bool> = OnceLock::new();
    *ELEVATED.get_or_init(|| {
        let mut token = null_mut();
        let mut info = TOKEN_ELEVATION::default();
        let mut len = 0;
        // SAFETY: the token handle is checked and closed once, and the out buffer's size is passed.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 { return false; }
            let read = GetTokenInformation(token, TokenElevation, (&raw mut info).cast(), size_of_val(&info) as u32, &mut len) != 0;
            CloseHandle(token);
            read && info.TokenIsElevated != 0
        }
    })
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}
