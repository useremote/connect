//! Keep this computer awake while it's plugged in and takes connections, so it can be reached: a Windows power request
//! that ends with the setting, the power cable or this app. The display may still turn off, except while someone watches:
//! a display that is off shows nothing to stream, so each stream turns the displays on and keeps them on.

#[cfg(windows)]
mod win {
    use std::{sync::{Mutex, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};
    use tokio::sync::oneshot;
    use windows_sys::{Win32::{Foundation::{CloseHandle, INVALID_HANDLE_VALUE}, UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT, SendInput}, System::{Power::*, Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0}}}, core::{GUID, w}};

    /// GUID_ACDC_POWER_SOURCE.
    const POWER_SOURCE: GUID = GUID::from_u128(0x5d3e9a59_e9d5_4b00_a6bd_ff34ff516548);
    /// GUID_SESSION_DISPLAY_STATUS: 0 off, 1 on, 2 dimmed.
    const DISPLAY_STATUS: GUID = GUID::from_u128(0x2b84c20e_ad23_4ddf_93db_05ffbd7efca5);
    const DEVICE_NOTIFY_CALLBACK: u32 = 2;
    /// How long a stream waits for a display that was off. A monitor takes a second or two to be there again.
    const WAKING: Duration = Duration::from_secs(4);

    /// The request, made once and then set and cleared, and whether it is set.
    static REQUEST: Mutex<Option<(isize, bool)>> = Mutex::new(None);

    pub fn plugged_in() -> bool {
        // SAFETY: SYSTEM_POWER_STATUS is plain data that the call fills in.
        let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
        // 1 = plugged in, 255 = unknown, as on some desktops.
        unsafe { GetSystemPowerStatus(&mut status) != 0 && status.ACLineStatus != 0 }
    }

    /// A new power request, which asks for nothing yet. `why` is static and shown by `powercfg /requests`.
    fn request(why: windows_sys::core::PCWSTR) -> Option<isize> {
        let context = REASON_CONTEXT { Version: 0, Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING, Reason: REASON_CONTEXT_0 { SimpleReasonString: why.cast_mut() } };
        // SAFETY: a filled context whose string is static.
        let handle = unsafe { PowerCreateRequest(&context) };
        (!handle.is_null() && handle != INVALID_HANDLE_VALUE).then_some(handle as isize)
    }

    /// The displays stay on while this exists. Closing the request ends it.
    pub struct Viewing(Option<isize>);

    impl Viewing {
        fn new() -> Self {
            let request = request(w!("Someone is connected to this computer."));
            // SAFETY: the request made above.
            if let Some(handle) = request { unsafe { PowerSetRequest(handle as _, PowerRequestDisplayRequired) }; }
            Self(request)
        }
    }

    impl Drop for Viewing {
        fn drop(&mut self) {
            // SAFETY: the request is this value's own, and closed once.
            if let Some(handle) = self.0.take() { unsafe { CloseHandle(handle as _) }; }
        }
    }

    /// Whether Windows last said that the displays are off.
    static OFF: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn display_changed(_: *const core::ffi::c_void, _: u32, setting: *const core::ffi::c_void) -> u32 {
        if !setting.is_null() {
            // SAFETY: Windows passes the setting this was registered for, whose value is one DWORD.
            let status = unsafe { (*setting.cast::<POWERBROADCAST_SETTING>()).Data[0] };
            OFF.store(status == 0, Ordering::SeqCst);
        }
        0
    }

    fn display_on() -> bool {
        !OFF.load(Ordering::SeqCst) && !crate::platform::monitors().is_empty()
    }

    /// The smallest input there is, a pixel there and back. The request alone doesn't turn on a display that is off.
    fn nudge() {
        let step = |by| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: by, dy: by, mouseData: 0, dwFlags: MOUSEEVENTF_MOVE, time: 0, dwExtraInfo: 0 } } };
        let events = [step(1), step(-1)];
        // SAFETY: two initialized events with their size.
        unsafe { SendInput(2, events.as_ptr(), size_of::<INPUT>() as i32) };
    }

    /// Someone starts to watch: keeps the displays on, and turns them on if they are off. What it returns with that says
    /// when the stream can start, and whether they were off. Dropping it stops the wait. While the computer is locked only
    /// its helper can turn them on (helper/src/lock.rs), and the stream has nothing to wait for here.
    pub fn view(locked: bool) -> (Viewing, Option<oneshot::Receiver<bool>>) {
        let viewing = Viewing::new();
        // Tests start streams, and must not touch the mouse of whoever runs them.
        #[cfg(test)]
        return (viewing, WAKES.take().filter(|_| !locked));
        #[cfg(not(test))]
        {
            if locked { return (viewing, None); }
            let (done, awake) = oneshot::channel();
            // Asking which displays there are takes a while, and so does turning one on.
            tokio::task::spawn_blocking(move || wake(done, display_on, nudge, WAKING));
            (viewing, Some(awake))
        }
    }

    // What the next view in a test waits for.
    #[cfg(test)]
    thread_local! { pub static WAKES: std::cell::Cell<Option<oneshot::Receiver<bool>>> = const { std::cell::Cell::new(None) }; }

    /// Turns the displays on if they are off, and then waits for one, but no longer than `most` or anybody wants to know.
    fn wake(done: oneshot::Sender<bool>, on: impl Fn() -> bool, nudge: impl FnOnce(), most: Duration) {
        let slept = !on();
        if slept && !done.is_closed() {
            crate::log::line("turning on the displays for a stream");
            nudge();
            wait(|| on() || done.is_closed(), most);
        }
        let _ = done.send(slept);
    }

    /// Until `ready`, or for `most`.
    fn wait(ready: impl Fn() -> bool, most: Duration) -> bool {
        let until = Instant::now() + most;
        while !ready() {
            if Instant::now() >= until { return false; }
            std::thread::sleep(Duration::from_millis(100));
        }
        true
    }

    pub fn keep(on: bool) {
        let mut slot = REQUEST.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            if !on { return; }
            // The handle lives as long as this process.
            let Some(handle) = request(w!("Remote Connect keeps this computer reachable.")) else { return };
            *slot = Some((handle, false));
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

    /// Has Windows say when the power cable goes in or out, and when the displays turn off or on. It says how they are
    /// now at once.
    pub fn watch_power() {
        let mut registration = std::ptr::null_mut();
        let mut callback = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(power_changed), Context: std::ptr::null_mut() };
        // SAFETY: Windows copies the parameters. The callback is a plain function, registered for the life of this process.
        unsafe { PowerSettingRegisterNotification(&POWER_SOURCE, DEVICE_NOTIFY_CALLBACK, (&raw mut callback).cast(), &mut registration) };
        let mut callback = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(display_changed), Context: std::ptr::null_mut() };
        // SAFETY: as above.
        unsafe { PowerSettingRegisterNotification(&DISPLAY_STATUS, DEVICE_NOTIFY_CALLBACK, (&raw mut callback).cast(), &mut registration) };
    }

    #[test]
    fn a_stream_waits_for_a_display_but_not_for_long() {
        use std::cell::Cell;
        let (looks, nudges) = (Cell::new(0), Cell::new(0));
        let on_at = |look: u32| { looks.set(0); let looks = &looks; move || { looks.set(looks.get() + 1); looks.get() >= look } };
        let nudge = || nudges.set(nudges.get() + 1);
        let (done, mut awake) = oneshot::channel();
        wake(done, on_at(1), nudge, WAKING);
        assert_eq!((awake.try_recv(), nudges.get()), (Ok(false), 0), "a display that is on needs no mouse");
        let (done, mut awake) = oneshot::channel();
        wake(done, on_at(3), nudge, WAKING);
        assert_eq!((awake.try_recv(), nudges.get(), looks.get()), (Ok(true), 1, 3), "and no longer than it takes");
        let from = Instant::now();
        let (done, mut awake) = oneshot::channel();
        wake(done, || false, nudge, Duration::from_millis(250));
        assert_eq!(awake.try_recv(), Ok(true), "the stream starts anyway");
        assert!(from.elapsed() >= Duration::from_millis(250) && from.elapsed() < WAKING);
        // The stream was stopped.
        let from = Instant::now();
        let (done, awake) = oneshot::channel();
        std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(150)); drop(awake); });
        wake(done, || false, nudge, WAKING);
        assert!(from.elapsed() < Duration::from_secs(2));
        assert_eq!(nudges.get(), 3);
    }

    /// Only asks. What Windows answers depends on where the tests run.
    #[test]
    #[ignore = "needs a display that is on"]
    fn windows_says_how_the_displays_are() {
        OFF.store(true, Ordering::SeqCst);
        watch_power();
        assert!(wait(display_on, Duration::from_secs(2)));
        let viewing = Viewing::new();
        assert!(viewing.0.is_some());
    }

    /// Turns the displays of this computer off, and on again as a stream does. Not on a computer with Modern Standby
    /// (`powercfg /a` lists S0): without its displays, that one goes to sleep. Run by hand:
    /// `cargo test --locked displays_wake -- --ignored --nocapture`
    #[test]
    #[ignore = "turns the displays off for a few seconds"]
    fn displays_wake_for_a_stream() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{DefWindowProcW, GetDesktopWindow, SC_MONITORPOWER, WM_SYSCOMMAND};
        /// Whatever happens above, the displays come back.
        struct Back;
        impl Drop for Back { fn drop(&mut self) { nudge(); } }
        watch_power();
        std::thread::sleep(Duration::from_millis(300));
        assert!(display_on(), "they must be on to begin with");
        let _back = Back;
        // SAFETY: the command Windows' own power button setting sends. 2 turns the displays off.
        unsafe { DefWindowProcW(GetDesktopWindow(), WM_SYSCOMMAND, SC_MONITORPOWER as usize, 2) };
        let off = wait(|| OFF.load(Ordering::SeqCst), Duration::from_secs(5));
        println!("off: {off}, outputs: {}", crate::platform::monitors().len());
        std::thread::sleep(Duration::from_secs(2));
        println!("two seconds later, outputs: {}", crate::platform::monitors().len());
        let from = Instant::now();
        let _viewing = Viewing::new();
        std::thread::sleep(Duration::from_secs(1));
        println!("the request alone turned them on: {}", !OFF.load(Ordering::SeqCst));
        nudge();
        let on = wait(display_on, WAKING);
        println!("on: {on} after {:?}, outputs: {}", from.elapsed(), crate::platform::monitors().len());
        assert!(off && on);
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
pub use win::{Viewing, keep, plugged_in, view, watch_power};
#[cfg(all(windows, test))]
pub use win::WAKES;

#[cfg(not(windows))]
pub fn plugged_in() -> bool { false }
#[cfg(not(windows))]
pub fn keep(_: bool) {}
#[cfg(not(windows))]
pub fn watch_power() {}
#[cfg(not(windows))]
pub struct Viewing;
#[cfg(not(windows))]
pub fn view(_: bool) -> (Viewing, Option<tokio::sync::oneshot::Receiver<bool>>) { (Viewing, None) }
