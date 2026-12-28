//! The question at this computer before its lock screen may be used from elsewhere (docs/uac-internals.md).
//!
//! Whoever may answer permission prompts remotely could also approve the prompt of the step that turns this on, so that
//! prompt doesn't prove that someone here agreed. This question does. It is on a desktop of its own that only
//! administrators and SYSTEM can open. Windows gives input only to the desktop in front, and only from programs that
//! belong to it, and nothing that acts for someone elsewhere does: the engine and Remote Connect run without
//! administrator rights, the helper's worker belongs to the ordinary desktop, and its processes for prompts and the lock
//! screen go to Winlogon's. No is the default, and the answer when nobody gives one.

use crate::observation::{input_desktop, locked_console};
use std::{io, ptr::null_mut, thread, time::Duration};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, GetLastError, LocalFree},
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        SECURITY_ATTRIBUTES,
    },
    System::StationsAndDesktops::{
        CloseDesktop, CreateDesktopW, DESKTOP_READOBJECTS, DESKTOP_SWITCHDESKTOP, HDESK,
        OpenDesktopW, OpenInputDesktop, SetThreadDesktop, SwitchDesktop,
    },
    UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
    },
};

/// Without an answer for this long it is No.
const WAIT: Duration = Duration::from_secs(60);
/// The process's exit code for No. 0 is Yes, and 1 that the question couldn't be asked.
pub const NO: i32 = 2;
/// Owned by administrators, and nobody else gets in. The same Windows user without administrator rights is somebody else.
const ACCESS: &str = "O:BAG:SYD:P(A;;GA;;;SY)(A;;GA;;;BA)";
const GENERIC_ALL: u32 = 0x1000_0000;

const TITLE: &str = "Use the lock screen remotely";
const TEXT: &str = "Allow the lock screen of this computer to be used remotely?\n\n\
    People with Administrative access will see the lock screen during a session and can type the PIN or password there. \
    What they type passes through your Remote Server, and whoever runs that server could read it.\n\n\
    Choose Yes only if you are at this computer and turned this on yourself. Without an answer it stays off.";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// A desktop nobody had before: one that exists already, made by another program, is refused.
struct Private {
    desktop: HDESK,
    name: String,
}

impl Private {
    fn new(access: &str) -> io::Result<Self> {
        let id: [u8; 16] = crate::channel::random().map_err(|_| io::ErrorKind::Other)?;
        Self::named(format!("RemoteQuestion{}", hex::encode(id)), access)
    }

    fn named(name: String, access: &str) -> io::Result<Self> {
        let (sddl, wide_name) = (wide(access), wide(&name));
        // CreateDesktopW opens one that exists for whoever may, and doesn't always say so. Between this and creating it,
        // only the name protects: nobody can guess it.
        // SAFETY: a NUL terminated name, and a handle closed once.
        unsafe {
            let other = OpenDesktopW(wide_name.as_ptr(), 0, 0, DESKTOP_READOBJECTS);
            let error = GetLastError();
            if !other.is_null() {
                CloseDesktop(other);
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            if error != ERROR_FILE_NOT_FOUND {
                return Err(io::Error::from_raw_os_error(error as i32));
            }
        }
        let mut descriptor = null_mut();
        // SAFETY: both strings are NUL terminated. Windows allocates the descriptor, and LocalFree ends it.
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
            let desktop = CreateDesktopW(
                wide_name.as_ptr(),
                null_mut(),
                null_mut(),
                0,
                GENERIC_ALL,
                &attributes,
            );
            let error = GetLastError();
            LocalFree(descriptor);
            if desktop.is_null() {
                return Err(io::Error::from_raw_os_error(error as i32));
            }
            Ok(Self { desktop, name })
        }
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        // SAFETY: this value's own handle, closed once. It fails while a thread is there, and then ends with the process.
        unsafe { CloseDesktop(self.desktop) };
    }
}

/// Windows refuses to change desktops while the computer is locked. So this goes on until it worked: someone who comes
/// back to a computer that locked during the question finds their own desktop.
fn put_back(before: HDESK) {
    // SAFETY: the handle lives as long as this process.
    until(|| unsafe { SwitchDesktop(before) } != 0, Duration::from_millis(200));
}

fn until(mut done: impl FnMut() -> bool, every: Duration) {
    while !done() {
        thread::sleep(every);
    }
}

/// Puts the desktop from before back in front, however the question ends.
struct Back(HDESK);

impl Drop for Back {
    fn drop(&mut self) {
        put_back(self.0);
    }
}

/// Asks, and returns whether someone at this computer chose Yes. The thread must own no window.
pub fn run() -> io::Result<bool> {
    // Not over the lock screen or a prompt.
    if locked_console() || !input_desktop("Default") {
        return Err(io::ErrorKind::ResourceBusy.into());
    }
    crate::desktop::real_pixels();
    let private = Private::new(ACCESS)?;
    // SAFETY: plain calls with handles owned here, and NUL terminated strings that outlive the message box.
    unsafe {
        let before = OpenInputDesktop(0, 0, DESKTOP_SWITCHDESKTOP);
        if before.is_null() || SetThreadDesktop(private.desktop) == 0 {
            return Err(io::Error::last_os_error());
        }
        let _back = Back(before);
        if SwitchDesktop(private.desktop) == 0 {
            return Err(io::Error::last_os_error());
        }
        let before = before as usize;
        thread::spawn(move || {
            thread::sleep(WAIT);
            put_back(before as HDESK);
            std::process::exit(NO);
        });
        let (text, title) = (wide(TEXT), wide(TITLE));
        let answer = MessageBoxW(
            null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST,
        );
        // An answer counts only while this desktop is in front.
        Ok(answer == IDYES && input_desktop(&private.name) && !locked_console())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opens(name: &str) -> bool {
        let name = wide(name);
        // SAFETY: a NUL terminated name, and a handle closed once.
        unsafe {
            let desktop = OpenDesktopW(name.as_ptr(), 0, 0, DESKTOP_READOBJECTS);
            !desktop.is_null() && CloseDesktop(desktop) != 0
        }
    }

    #[test]
    fn putting_the_desktop_back_goes_on_until_it_worked() {
        let mut tries = 0;
        until(
            || {
                tries += 1;
                tries == 4
            },
            Duration::from_millis(1),
        );
        assert_eq!(tries, 4);
    }

    /// These desktops are never put in front.
    #[test]
    fn a_desktop_that_exists_is_refused_also_to_somebody_who_may_open_it() {
        let everyone = "D:(A;;GA;;;WD)";
        let first = Private::new(everyone).unwrap();
        assert!(opens(&first.name));
        let again = Private::named(first.name.clone(), everyone).map(|_| ());
        assert_eq!(again.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn only_administrators_can_open_the_desktop_of_the_question() {
        // Without administrator rights a program may not make somebody else the owner, so this test leaves that out.
        let private = Private::new(ACCESS.strip_prefix("O:BAG:SY").unwrap()).unwrap();
        // SAFETY: a plain query.
        let administrator = unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() } != 0;
        assert_eq!(
            opens(&private.name),
            administrator,
            "this user without administrator rights is refused"
        );
        assert!(opens("Default"), "and it isn't refused everywhere");
        // Somebody who made a desktop with that name first would hold the right to use it.
        let again = Private::named(private.name.clone(), "D:(A;;GA;;;WD)")
            .map(|_| ())
            .unwrap_err();
        assert!(
            matches!(
                again.kind(),
                io::ErrorKind::AlreadyExists | io::ErrorKind::PermissionDenied
            ),
            "{again:?}"
        );
        assert!(!input_desktop(&private.name));
    }
}
