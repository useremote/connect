//! Keep this computer awake while it's plugged in and takes connections, so it can be reached: a Windows power request
//! that ends with the setting, the power cable or this app. The display may still turn off.

#[cfg(windows)]
mod win {
    use std::sync::Mutex;
    use windows_sys::{Win32::{Foundation::INVALID_HANDLE_VALUE, System::{Power::*, Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0}}}, core::{GUID, w}};

    /// GUID_ACDC_POWER_SOURCE.
    const POWER_SOURCE: GUID = GUID::from_u128(0x5d3e9a59_e9d5_4b00_a6bd_ff34ff516548);
    const DEVICE_NOTIFY_CALLBACK: u32 = 2;

    /// The request, made once and then set and cleared, and whether it is set.
    static REQUEST: Mutex<Option<(isize, bool)>> = Mutex::new(None);

    pub fn plugged_in() -> bool {
        // SAFETY: SYSTEM_POWER_STATUS is plain data that the call fills in.
        let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
        // 1 = plugged in, 255 = unknown, as on some desktops.
        unsafe { GetSystemPowerStatus(&mut status) != 0 && status.ACLineStatus != 0 }
    }

    pub fn keep(on: bool) {
        let mut slot = REQUEST.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            if !on { return; }
            let context = REASON_CONTEXT { Version: 0, Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
                Reason: REASON_CONTEXT_0 { SimpleReasonString: w!("Remote Connect keeps this computer reachable.").cast_mut() } };
            // SAFETY: a filled context whose string is static. The handle lives as long as this process.
            let handle = unsafe { PowerCreateRequest(&context) };
            if handle.is_null() || handle == INVALID_HANDLE_VALUE { return; }
            *slot = Some((handle as isize, false));
        }
        let Some((handle, set)) = slot.as_mut() else { return };
        if *set == on { return; }
        // SAFETY: the request made above.
        let done = unsafe {
            if on { PowerSetRequest(*handle as _, PowerRequestSystemRequired) } else { PowerClearRequest(*handle as _, PowerRequestSystemRequired) }
        };
        if done != 0 { *set = on; }
    }

    unsafe extern "system" fn power_changed(_: *const core::ffi::c_void, _: u32, _: *const core::ffi::c_void) -> u32 {
        crate::changed();
        0
    }

    /// Has Windows say when the power cable goes in or out.
    pub fn watch_power() {
        let mut registration = std::ptr::null_mut();
        let mut callback = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(power_changed), Context: std::ptr::null_mut() };
        // SAFETY: Windows copies the parameters. The callback is a plain function, registered for the life of this process.
        unsafe { PowerSettingRegisterNotification(&POWER_SOURCE, DEVICE_NOTIFY_CALLBACK, (&raw mut callback).cast(), &mut registration) };
    }

    #[test]
    fn requests_are_set_and_cleared_once() {
        keep(false);
        assert!(REQUEST.lock().unwrap().is_none(), "nothing asked, nothing made");
        keep(true);
        keep(true);
        assert_eq!(REQUEST.lock().unwrap().map(|r| r.1), Some(true));
        keep(false);
        assert_eq!(REQUEST.lock().unwrap().map(|r| r.1), Some(false));
    }
}

#[cfg(windows)]
pub use win::{keep, plugged_in, watch_power};

#[cfg(not(windows))]
pub fn plugged_in() -> bool { false }
#[cfg(not(windows))]
pub fn keep(_: bool) {}
#[cfg(not(windows))]
pub fn watch_power() {}
