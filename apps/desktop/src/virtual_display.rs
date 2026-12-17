//! The host owns display enumeration, permissions and Windows changes.
//! Driver setup uses the same pinned script as the installer. Tests never call Windows display APIs.
#[cfg(windows)]
#[allow(dead_code)]
mod driver_settings;
mod layout;
use layout::{Change, Screen};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

pub const HARDWARE_ID: &str = "Root\\MttVDD";
pub const RESOLUTIONS: [(u32, u32); 3] = [(1920, 1080), (2560, 1440), (3840, 2160)];
pub const RATES: [u32; 3] = [60, 120, 144];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
}

impl Mode {
    pub const DEFAULT: Mode = Mode { width: 1920, height: 1080, hz: 60 };

    pub fn all() -> Vec<Mode> {
        RESOLUTIONS
            .iter()
            .flat_map(|&(width, height)| RATES.iter().map(move |&hz| Mode { width, height, hz }))
            .collect()
    }

    /// Only `WIDTHxHEIGHT@HZ` naming a mode from the fixed list.
    pub fn parse(text: &str) -> Option<Mode> {
        let (size, hz) = text.split_once('@')?;
        let (width, height) = size.split_once('x')?;
        let number = |s: &str| {
            let canonical = !s.is_empty() && s.len() <= 5 && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit());
            canonical.then(|| s.parse().ok()).flatten()
        };
        let mode = Mode { width: number(width)?, height: number(height)?, hz: number(hz)? };
        Mode::all().contains(&mode).then_some(mode)
    }

    pub fn name(self) -> String {
        format!("{}x{}@{}", self.width, self.height, self.hz)
    }
}

/// The virtual monitor as Windows reports it now.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    /// Its GDI name, such as `\\.\DISPLAY3`.
    pub device: String,
    pub attached: bool,
    /// Its current mode, when attached and on the fixed list.
    pub mode: Option<Mode>,
    /// Other displays on the desktop now.
    pub others_attached: usize,
}

/// What reads and changes this computer. Tests use a mock; only the app gets Windows'.
pub trait System: Sync {
    /// A present display adapter has the driver bound, even if it has not started.
    fn installed(&self) -> bool;
    fn screens(&self) -> Vec<Screen> { Vec::new() }
    fn change(&self, _: Change, _: Mode) -> Result<(), String> { Err("Display controls require Windows.".into()) }
    /// The virtual monitor, once Windows has started the driver.
    fn output(&self) -> Option<Output>;
    /// Attaches the monitor at `mode`, or detaches it for None.
    fn apply(&self, device: &str, mode: Option<Mode>) -> Result<(), String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// No driver.
    Missing,
    /// Installed, but Windows hasn't started it (disabled, or waiting for a restart).
    Unavailable,
    Off,
    /// On, at a mode from the list or at one set elsewhere (None).
    On(Option<Mode>),
}

impl State {
    fn name(self) -> &'static str {
        match self {
            State::Missing => "missing",
            State::Unavailable => "unavailable",
            State::Off => "off",
            State::On(_) => "on",
        }
    }
}

pub fn state(system: &dyn System) -> State {
    if !system.installed() {
        return State::Missing;
    }
    match system.output() {
        None => State::Unavailable,
        Some(o) if o.attached => State::On(o.mode),
        Some(_) => State::Off,
    }
}

/// Turns the virtual display on at `mode` (or its current or saved mode), or off. Never installs anything.
pub fn switch(system: &dyn System, on: bool, mode: Option<Mode>, saved: Mode) -> Result<State, String> {
    if !system.installed() {
        return Err("The virtual display driver isn't installed. Install it in Remote settings.".into());
    }
    let output = system.output().ok_or("Windows hasn't started the virtual display. Restart this computer, then try again.")?;
    if on {
        let mode = mode.or(output.mode.filter(|_| output.attached)).unwrap_or(saved);
        if !(output.attached && output.mode == Some(mode)) {
            system.apply(&output.device, Some(mode))?;
        }
    } else if output.attached {
        if output.others_attached == 0 {
            return Err("The virtual display is the only display on, so it stays on.".into());
        }
        system.apply(&output.device, None)?;
    }
    Ok(state(system))
}

/// This computer's choices, in `virtual-display.json` beside settings.json.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choices {
    /// The dashboard's owner may switch it during a session. On unless turned off here.
    pub dashboard: bool,
    /// The mode it turns on at.
    pub mode: Mode,
}

impl Default for Choices {
    fn default() -> Self {
        Choices { dashboard: true, mode: Mode::DEFAULT }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct File {
    dashboard: bool,
    mode: String,
}

const FILE: &str = "virtual-display.json";

/// No file is the defaults. A damaged one allows the dashboard nothing.
fn read(dir: &Path) -> Choices {
    match fs::read(dir.join(FILE)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Choices::default(),
        Err(_) => Choices { dashboard: false, mode: Mode::DEFAULT },
        Ok(bytes) => match serde_json::from_slice::<File>(&bytes) {
            Ok(f) => Choices { dashboard: f.dashboard, mode: Mode::parse(&f.mode).unwrap_or(Mode::DEFAULT) },
            Err(_) => Choices { dashboard: false, mode: Mode::DEFAULT },
        },
    }
}

/// The app's folder, set at launch. While unset, the dashboard is allowed nothing.
static DIR: OnceLock<PathBuf> = OnceLock::new();

fn ceilings() -> std::sync::MutexGuard<'static, std::collections::HashMap<PathBuf, bool>> {
    static CEILING: OnceLock<Mutex<std::collections::HashMap<PathBuf, bool>>> = OnceLock::new();
    CEILING.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Pins what the file allows at launch: an edit behind the window's back (or deleting a file that said no)
/// never lets the dashboard in. Only the window widens it.
pub fn set_dir(dir: Option<&Path>) {
    if let Some(dir) = dir {
        ceilings().insert(dir.to_path_buf(), read(dir).dashboard);
        let _ = DIR.set(dir.to_path_buf());
    }
}

pub fn choices(dir: Option<&Path>) -> Choices {
    let Some(dir) = dir else { return Choices { dashboard: false, mode: Mode::DEFAULT } };
    let mut c = read(dir);
    if let Some(&ceiling) = ceilings().get(dir) {
        c.dashboard &= ceiling;
    }
    c
}

/// Saved by the window only.
pub fn save(dir: Option<&Path>, choices: Choices) -> Result<(), String> {
    static SAVE: Mutex<()> = Mutex::new(());
    let _save = SAVE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = dir.ok_or("Remote Host cannot locate its settings.")?;
    let file = File { dashboard: choices.dashboard, mode: choices.mode.name() };
    let write = || -> Result<(), Box<dyn std::error::Error>> {
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&mut tmp, &file)?;
        tmp.flush()?;
        tmp.persist(dir.join(FILE))?;
        Ok(())
    };
    write().map_err(|e| format!("Couldn't save the virtual display setting: {e}"))?;
    ceilings().insert(dir.to_path_buf(), choices.dashboard);
    Ok(())
}

/// What the window shows.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// missing, unavailable, off or on.
    pub state: &'static str,
    pub mode: Option<String>,
    /// The mode it turns on at.
    pub saved_mode: String,
    pub modes: Vec<String>,
    pub dashboard: bool,
    pub supported: bool,
    pub screens: Vec<Screen>,
}

pub fn status_with(system: &dyn System, choices: Choices) -> Status {
    let now = state(system);
    Status {
        state: now.name(),
        mode: match now {
            State::On(m) => m.map(Mode::name),
            _ => None,
        },
        saved_mode: choices.mode.name(),
        modes: Mode::all().into_iter().map(Mode::name).collect(),
        dashboard: choices.dashboard,
        supported: cfg!(windows),
        screens: system.screens(),
    }
}

pub fn status() -> Status {
    status_with(system(), choices(DIR.get().map(PathBuf::as_path)))
}

pub fn edit_local(raw: &str) -> Result<(), String> {
    let change = Change::parse(raw).ok_or("Invalid display change.")?;
    let c = choices(DIR.get().map(PathBuf::as_path));
    if crate::settings::locked() || (!c.dashboard && !change.real_only(&system().screens())) {
        return Err("Display controls are off.".into());
    }
    if !change.real_only(&system().screens()) && !system().installed() {
        return Err("Virtual display driver missing.".into());
    }
    let mut slot = remote_state();
    if slot.busy { return Err("Displays are still changing.".into()); }
    slot.busy = true;
    drop(slot);
    let result = system().change(change, c.mode);
    remote_state().busy = false;
    result
}

/// From the window: on or off, at a mode, saved as the mode to turn on at.
pub fn set_local(on: bool, mode: Option<&str>) -> Result<State, String> {
    let dir = DIR.get().map(PathBuf::as_path);
    let mode = match mode {
        Some(m) => Some(Mode::parse(m).ok_or("Choose a resolution and refresh rate from the list.")?),
        None => None,
    };
    let mut c = choices(dir);
    if !c.dashboard || crate::settings::locked() {
        return Err("Virtual displays are off.".into());
    }
    if let Some(mode) = mode {
        c.mode = mode;
        save(dir, c)?;
    }
    switch(system(), on, mode, c.mode)
}

/// A dashboard request, as the viewer's line `virtual on WIDTHxHEIGHT@HZ` or `virtual off`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Change(Change),
    On(Mode),
    Off,
}

impl Request {
    pub fn parse(line: &str) -> Option<Request> {
        match line.strip_prefix("virtual ")? {
            "off" => Some(Request::Off),
            command if command.starts_with("edit ") => Change::parse(&command[5..]).map(Request::Change),
            rest => Mode::parse(rest.strip_prefix("on ")?).map(Request::On),
        }
    }

    pub fn event(&self) -> &'static str {
        match self {
            Request::Change(_) => "display change requested by the dashboard",
            Request::On(_) => "virtual display turned on by the dashboard",
            Request::Off => "virtual display turned off by the dashboard",
        }
    }
}

/// The gates a dashboard request passes, in order. `displays` is the stream's permission after this
/// computer's own limit. Nothing here can install the driver.
pub fn admit(displays: bool, held: bool, locked: bool, dashboard: bool, installed: bool, busy: bool, since_last: Option<Duration>) -> Result<(), &'static str> {
    if held || locked {
        return Err("The emergency lock is on.");
    }
    if !displays {
        return Err("This stream may not switch displays.");
    }
    if !dashboard {
        return Err("This computer doesn't let the dashboard switch its virtual display.");
    }
    if !installed {
        return Err("The virtual display driver isn't installed on this computer.");
    }
    if busy || since_last.is_some_and(|d| d < MIN_INTERVAL) {
        return Err("The virtual display is still changing.");
    }
    Ok(())
}

const MIN_INTERVAL: Duration = Duration::from_secs(2);

struct Remote {
    busy: bool,
    last: Option<Instant>,
}

fn remote_state() -> std::sync::MutexGuard<'static, Remote> {
    static REMOTE: Mutex<Remote> = Mutex::new(Remote { busy: false, last: None });
    REMOTE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn changing() -> bool {
    remote_state().busy
}

/// Admits a dashboard request and claims the one slot. Run [`Admitted::run`] off the async thread.
pub fn admit_remote(request: Request, displays: bool, held: bool) -> Result<Admitted, &'static str> {
    let dashboard = choices(DIR.get().map(PathBuf::as_path)).dashboard;
    let real_only = matches!(&request, Request::Change(change) if change.real_only(&system().screens()));
    let mut r = remote_state();
    let since = r.last.map(|t| t.elapsed());
    admit(displays, held, crate::settings::locked(), dashboard || real_only, real_only || system().installed(), r.busy, since)?;
    r.busy = true;
    r.last = Some(Instant::now());
    Ok(Admitted(request))
}

pub struct Admitted(pub Request);

impl Admitted {
    /// Checks the lock and the opt-in again just before acting.
    pub fn run(self) -> Result<State, String> {
        let result = (|| {
            let real_only = matches!(&self.0, Request::Change(change) if change.real_only(&system().screens()));
            if crate::settings::locked() || (!real_only && !choices(DIR.get().map(PathBuf::as_path)).dashboard) {
                return Err("Canceled: the lock or this computer's setting changed.".to_owned());
            }
            let saved = choices(DIR.get().map(PathBuf::as_path)).mode;
            match self.0 {
                Request::Change(change) => {
                    system().change(change, saved)?;
                    Ok(state(system()))
                }
                Request::On(mode) => switch(system(), true, Some(mode), saved),
                Request::Off => switch(system(), false, None, saved),
            }
        })();
        let mut r = remote_state();
        record_error(result.as_ref().err().cloned());
        r.busy = false;
        r.last = Some(Instant::now());
        result
    }
}

static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);
pub fn record_error(error: Option<String>) {
    *LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()) = error;
}

pub fn report(monitors: &[crate::platform::Monitor]) -> Value {
    let c = choices(DIR.get().map(PathBuf::as_path));
    let locked = crate::settings::locked();
    let mut offer = advertised_with(system(), c, locked)
        .unwrap_or_else(|| json!({"state":"unavailable","modes":[]}));
    let reason = if locked { "Emergency lock is on." }
        else if !c.dashboard { "Virtual displays are off in host settings." }
        else if !system().installed() { "Virtual display driver is missing." }
        else if offer["state"] == "unavailable" { "Restart the host to start the driver." }
        else { "" };
    offer["reason"] = json!(reason);
    offer["error"] = json!(*LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()));
    offer["screens"] = json!(system().screens().iter().map(|screen| {
        let mut row = json!(screen);
        row["stream"] = json!(monitors.iter().position(|m| m.device == screen.device()));
        row
    }).collect::<Vec<_>>());
    offer
}

fn advertised_with(system: &dyn System, choices: Choices, locked: bool) -> Option<Value> {
    if locked || !choices.dashboard {
        return None;
    }
    let now = state(system);
    if now == State::Missing {
        return None;
    }
    let mode = match now {
        State::On(m) => m.map(Mode::name),
        _ => None,
    };
    Some(json!({ "state": now.name(), "mode": mode, "savedMode": choices.mode.name(),
        "modes": Mode::all().into_iter().map(Mode::name).collect::<Vec<_>>() }))
}

#[cfg(test)]
fn system() -> &'static dyn System {
    &tests::UNINSTALLED
}

#[cfg(all(not(test), windows))]
fn system() -> &'static dyn System {
    &win::Windows
}

#[cfg(all(not(test), not(windows)))]
fn system() -> &'static dyn System {
    struct Unsupported;
    impl System for Unsupported {
        fn installed(&self) -> bool { false }
        fn output(&self) -> Option<Output> { None }
        fn apply(&self, _: &str, _: Option<Mode>) -> Result<(), String> { Err("Not supported.".into()) }
    }
    &Unsupported
}

/// A hardware registration left over from an incomplete installation has no driver key.
#[cfg(any(windows, test))]
fn bound_adapter(hardware_ids: &[u16], driver_key: Option<&[u16]>) -> bool {
    driver_key.is_some_and(|key| key.first().is_some_and(|&c| c != 0))
        && hardware_ids.split(|&c| c == 0).any(|id| String::from_utf16_lossy(id).eq_ignore_ascii_case(HARDWARE_ID))
}

/// Never compiled into tests.
#[cfg(all(windows, not(test)))]
mod win {
    use super::{Mode, Output, System, bound_adapter};
    use std::ptr::null;
    use windows_sys::Win32::{
        Devices::DeviceAndDriverInstallation::{
            DIGCF_PRESENT, GUID_DEVCLASS_DISPLAY, HDEVINFO, SP_DEVINFO_DATA, SPDRP_HARDWAREID, SPDRP_DRIVER,
            SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceRegistryPropertyW,
        },
        Foundation::INVALID_HANDLE_VALUE,
        Graphics::Gdi::{
            CDS_NORESET, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_BADMODE, DISP_CHANGE_RESTART,
            DISP_CHANGE_SUCCESSFUL, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICEW, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT,
            DM_PELSWIDTH, DM_POSITION, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW, EnumDisplaySettingsW,
        },
        UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_XVIRTUALSCREEN},
    };

    use super::{Change, Screen};
    include!("virtual_display/windows_layout.rs");
    pub struct Windows;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn text(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    /// A present display adapter with a driver binding, not just a registered device.
    fn has_device() -> bool {
        // SAFETY: the set is destroyed below; the buffers are sized as passed.
        unsafe {
            let set = SetupDiGetClassDevsW(&GUID_DEVCLASS_DISPLAY, null(), std::ptr::null_mut(), DIGCF_PRESENT);
            if set == INVALID_HANDLE_VALUE as HDEVINFO {
                return false;
            }
            let mut found = false;
            for i in 0..256 {
                let mut data = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
                if SetupDiEnumDeviceInfo(set, i, &mut data) == 0 {
                    break;
                }
                let mut buf = [0u16; 512];
                let ok = SetupDiGetDeviceRegistryPropertyW(set, &data, SPDRP_HARDWAREID, std::ptr::null_mut(),
                    buf.as_mut_ptr().cast(), size_of_val(&buf) as u32, std::ptr::null_mut());
                if ok == 0 { continue; }
                let mut key = [0u16; 512];
                let bound = SetupDiGetDeviceRegistryPropertyW(set, &data, SPDRP_DRIVER, std::ptr::null_mut(),
                    key.as_mut_ptr().cast(), size_of_val(&key) as u32, std::ptr::null_mut());
                if bound_adapter(&buf, (bound != 0).then_some(&key)) {
                    found = true;
                    break;
                }
            }
            SetupDiDestroyDeviceInfoList(set);
            found
        }
    }

    /// The driver names its adapter "Virtual Display Driver", with the hardware id as its device id.
    fn is_virtual(d: &DISPLAY_DEVICEW) -> bool {
        text(&d.DeviceID).to_ascii_lowercase().contains("mttvdd") || text(&d.DeviceString) == "Virtual Display Driver"
    }

    fn current_mode(device: &[u16]) -> Option<Mode> {
        let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        // SAFETY: a NUL-terminated name and a sized DEVMODEW.
        if unsafe { EnumDisplaySettingsW(device.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm) } == 0 {
            return None;
        }
        let mode = Mode { width: dm.dmPelsWidth, height: dm.dmPelsHeight, hz: dm.dmDisplayFrequency };
        Some(mode)
    }

    impl System for Windows {
        fn screens(&self) -> Vec<Screen> { active() }
        fn change(&self, change: Change, saved: Mode) -> Result<(), String> { change_layout(change, saved) }
        fn installed(&self) -> bool {
            has_device()
        }

        fn output(&self) -> Option<Output> {
            let all = devices();
            let &(id, _, attached) = all.iter().filter(|(_, v, _)| *v)
                .max_by_key(|(_, _, on)| *on)?;
            let device = format!(r"\\.\DISPLAY{id}");
            let mode = if attached { current_mode(&wide(&device)) } else { None };
            let others_attached = all.iter().filter(|(other, _, on)| *on && *other != id).count();
            Some(Output { device, attached, mode, others_attached })
        }

        fn apply(&self, device: &str, mode: Option<Mode>) -> Result<(), String> {
            let name = wide(device);
            let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            dm.dmFields = DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT;
            if let Some(mode) = mode {
                // A spare output may already exist before the first custom mode or reload.
                let _ = super::driver_settings::repair_missing();
                dm.dmFields |= DM_DISPLAYFREQUENCY;
                dm.dmPelsWidth = mode.width;
                dm.dmPelsHeight = mode.height;
                dm.dmDisplayFrequency = mode.hz;
                let attached = current_mode(&name).is_some();
                // SAFETY: plain metrics; the union's position member is the display one.
                unsafe {
                    if attached {
                        let mut now = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
                        if EnumDisplaySettingsW(name.as_ptr(), ENUM_CURRENT_SETTINGS, &mut now) != 0 {
                            dm.Anonymous1.Anonymous2.dmPosition = now.Anonymous1.Anonymous2.dmPosition;
                        }
                    } else {
                        // To the right of everything on the desktop now.
                        dm.Anonymous1.Anonymous2.dmPosition.x = GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN);
                    }
                }
            }
            // SAFETY: NUL-terminated name and a sized DEVMODEW; the second call applies the saved change.
            let result = unsafe {
                let staged = ChangeDisplaySettingsExW(name.as_ptr(), &dm, std::ptr::null_mut(), CDS_UPDATEREGISTRY | CDS_NORESET, null());
                if staged == DISP_CHANGE_SUCCESSFUL { ChangeDisplaySettingsExW(null(), null(), std::ptr::null_mut(), 0, null()) } else { staged }
            };
            match result {
                DISP_CHANGE_SUCCESSFUL => Ok(()),
                DISP_CHANGE_RESTART => Err("Windows needs a restart to change this display.".into()),
                DISP_CHANGE_BADMODE => Err("The virtual display doesn't offer that mode.".into()),
                other => Err(format!("Windows refused the display change ({other}).")),
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// What the module-level system is in tests: no driver.
    pub struct Uninstalled;
    impl System for Uninstalled {
        fn installed(&self) -> bool { false }
        fn output(&self) -> Option<Output> { None }
        fn apply(&self, _: &str, _: Option<Mode>) -> Result<(), String> { panic!("nothing is applied without a driver") }
    }
    pub static UNINSTALLED: Uninstalled = Uninstalled;

    /// A computer with or without the driver and other displays, recording what it was asked.
    struct Fake {
        installed: bool,
        output: Mutex<Option<Output>>,
        applied: Mutex<Vec<Option<Mode>>>,
    }

    impl Fake {
        fn new(installed: bool, output: Option<Output>) -> Self {
            Fake { installed, output: Mutex::new(output), applied: Mutex::default() }
        }
    }

    impl System for Fake {
        fn installed(&self) -> bool { self.installed }
        fn output(&self) -> Option<Output> { self.output.lock().unwrap().clone() }
        fn apply(&self, device: &str, mode: Option<Mode>) -> Result<(), String> {
            assert_eq!(device, "\\\\.\\DISPLAY3");
            self.applied.lock().unwrap().push(mode);
            if let Some(o) = self.output.lock().unwrap().as_mut() {
                o.attached = mode.is_some();
                o.mode = mode;
            }
            Ok(())
        }
    }

    fn output(attached: bool, mode: Option<Mode>, others: usize) -> Option<Output> {
        Some(Output { device: "\\\\.\\DISPLAY3".into(), attached, mode, others_attached: others })
    }

    const QHD120: Mode = Mode { width: 2560, height: 1440, hz: 120 };

    #[test]
    fn modes_come_from_the_fixed_list_only() {
        assert_eq!(Mode::all().len(), 9);
        assert_eq!(Mode::parse("2560x1440@120"), Some(QHD120));
        for bad in ["1920x1080@75", "1280x720@60", "1920x1080", "1920X1080@60", "+1920x1080@60", " 1920x1080@60",
            "1920x1080@60 ", "01920x1080@60", "1920x1080@060x", "", "x@", "99999999999x1080@60"] {
            assert_eq!(Mode::parse(bad), None, "{bad}");
        }
        for m in Mode::all() {
            assert_eq!(Mode::parse(&m.name()), Some(m));
        }
    }

    #[test]
    fn an_unbound_device_still_needs_the_official_installer() {
        let ids: Vec<_> = HARDWARE_ID.encode_utf16().collect();
        assert!(!bound_adapter(&ids, None));
        assert!(!bound_adapter(&ids, Some(&[0])));
        assert!(bound_adapter(&ids, Some(&[65, 0])));
        assert!(!bound_adapter(&[66, 0], Some(&[65, 0])));
    }

    #[test]
    fn reads_its_state() {
        assert_eq!(state(&Fake::new(false, None)), State::Missing);
        assert_eq!(state(&Fake::new(true, None)), State::Unavailable);
        assert_eq!(state(&Fake::new(true, output(false, None, 1))), State::Off);
        assert_eq!(state(&Fake::new(true, output(true, Some(QHD120), 1))), State::On(Some(QHD120)));
    }

    #[test]
    fn switching_turns_on_off_and_changes_the_mode() {
        let fake = Fake::new(true, output(false, None, 1));
        assert_eq!(switch(&fake, true, None, QHD120), Ok(State::On(Some(QHD120))), "off turns on at the saved mode");
        assert_eq!(switch(&fake, true, None, Mode::DEFAULT), Ok(State::On(Some(QHD120))), "on keeps its current mode");
        assert_eq!(switch(&fake, true, Some(Mode::DEFAULT), QHD120), Ok(State::On(Some(Mode::DEFAULT))));
        assert_eq!(switch(&fake, false, None, QHD120), Ok(State::Off));
        assert_eq!(switch(&fake, false, None, QHD120), Ok(State::Off), "off again does nothing");
        assert_eq!(*fake.applied.lock().unwrap(), vec![Some(QHD120), Some(Mode::DEFAULT), None]);
    }

    #[test]
    fn switching_never_installs_and_keeps_the_last_display() {
        let missing = Fake::new(false, None);
        assert!(switch(&missing, true, None, Mode::DEFAULT).unwrap_err().contains("isn't installed"));
        assert!(switch(&Fake::new(true, None), true, None, Mode::DEFAULT).unwrap_err().contains("Restart"));
        let alone = Fake::new(true, output(true, Some(Mode::DEFAULT), 0));
        assert!(switch(&alone, false, None, Mode::DEFAULT).unwrap_err().contains("only display"));
        assert!(alone.applied.lock().unwrap().is_empty());
    }

    #[test]
    fn dashboard_requests_pass_every_gate() {
        let ok = |displays, held, locked, dashboard, installed, busy, since| admit(displays, held, locked, dashboard, installed, busy, since);
        assert_eq!(ok(true, false, false, true, true, false, None), Ok(()));
        assert_eq!(ok(true, false, false, true, true, false, Some(Duration::from_secs(5))), Ok(()));
        assert!(ok(false, false, false, true, true, false, None).is_err(), "the displays permission");
        assert!(ok(true, true, false, true, true, false, None).is_err(), "held");
        assert!(ok(true, false, true, true, true, false, None).is_err(), "the lock");
        assert!(ok(true, false, false, false, true, false, None).is_err(), "this computer's opt-in");
        assert!(ok(true, false, false, true, false, false, None).is_err(), "not installed: the dashboard never installs");
        assert!(ok(true, false, false, true, true, true, None).is_err(), "one at a time");
        assert!(ok(true, false, false, true, true, false, Some(Duration::from_millis(500))).is_err(), "not too often");
        // In tests the computer has no driver, so a real request is refused before anything runs.
        assert!(admit_remote(Request::Off, true, false).is_err());
    }

    #[test]
    fn reads_only_supported_display_requests() {
        assert_eq!(Request::parse(r#"virtual edit "add""#), Some(Request::Change(Change::Add)));
        assert_eq!(Request::parse(r#"virtual edit {"remove":42}"#), Some(Request::Change(Change::Remove(42))));
        assert_eq!(Request::parse(r#"virtual edit {"remove":-1}"#), None);
        assert_eq!(Request::parse("virtual off"), Some(Request::Off));
        assert_eq!(Request::parse("virtual on 3840x2160@144"), Some(Request::On(Mode { width: 3840, height: 2160, hz: 144 })));
        for bad in ["virtual on", "virtual on 1920x1080@75", "virtual install", "virtual  off", "virtual off ", "virtualoff", "display 0"] {
            assert_eq!(Request::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_opt_in_defaults_on_and_never_widens_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()), Choices::default(), "no file: on, at 1080p60");
        fs::write(dir.path().join(FILE), "{").unwrap();
        assert!(!read(dir.path()).dashboard, "a damaged file allows nothing");
        save(Some(dir.path()), Choices { dashboard: false, mode: QHD120 }).unwrap();
        assert_eq!(choices(Some(dir.path())), Choices { dashboard: false, mode: QHD120 });
        fs::remove_file(dir.path().join(FILE)).unwrap();
        assert!(!choices(Some(dir.path())).dashboard, "deleting a no behind the window's back doesn't say yes");
        save(Some(dir.path()), Choices { dashboard: true, mode: QHD120 }).unwrap();
        assert!(choices(Some(dir.path())).dashboard, "the window widens it");
        assert!(!choices(None).dashboard, "an unknown folder allows nothing");
    }

    #[test]
    fn the_health_report_offers_it_only_when_allowed() {
        let on = Fake::new(true, output(true, Some(QHD120), 1));
        let report = advertised_with(&on, Choices::default(), false).unwrap();
        assert_eq!(report["state"], "on");
        assert_eq!(report["mode"], "2560x1440@120");
        assert_eq!(report["modes"].as_array().unwrap().len(), 9);
        assert!(advertised_with(&on, Choices::default(), true).is_none(), "the lock");
        assert!(advertised_with(&on, Choices { dashboard: false, mode: Mode::DEFAULT }, false).is_none(), "the opt-in");
        assert!(advertised_with(&Fake::new(false, None), Choices::default(), false).is_none(), "no driver");
        assert_eq!(status_with(&Fake::new(true, None), Choices::default()).state, "unavailable");
    }

    #[test]
    fn unreadable_preferences_deny_dashboard_control() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(FILE)).unwrap();
        assert!(!choices(Some(dir.path())).dashboard);
    }

    /// installer-vdd.nsh as generated from installer-vdd.ps1: comment and blank lines dropped, then whole lines in
    /// NSIS strings short enough for NSIS's 1024-character limit, appended to the buffer in $R1.
    fn installer_nsh(ps1: &str) -> String {
        fn push(out: &mut String, chunk: &str) {
            let escaped: String = chunk.chars().map(|c| match c {
                '$' => "$$".into(),
                '"' => "$\\\"".into(),
                '\n' => "$\\n".into(),
                '\t' => "$\\t".into(),
                c => c.to_string(),
            }).collect();
            out.push_str(&format!("  StrCpy $R0 \"{escaped}\"\n  System::Call 'kernel32::lstrcatW(p R1, t R0)'\n"));
        }
        let mut out = String::from("; Generated from installer-vdd.ps1. Do not edit: see that file.\n!macro RemoteVddScript\n");
        let mut chunk = String::new();
        for line in ps1.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("//")) {
            assert!(line.len() < 800, "line too long for NSIS: {line}");
            if chunk.len() + line.len() >= 800 {
                push(&mut out, &chunk);
                chunk.clear();
            }
            chunk.push_str(line);
            chunk.push('\n');
        }
        push(&mut out, &chunk);
        out.push_str("!macroend\n");
        out
    }

    #[test]
    fn installer_script_is_generated_and_fits_one_command_line() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let ps1 = fs::read_to_string(root.join("installer-vdd.ps1")).unwrap().replace("\r\n", "\n");
        let nsh = installer_nsh(&ps1);
        if std::env::var_os("REMOTE_WRITE_INSTALLER_SCRIPT").is_some() {
            fs::write(root.join("installer-vdd.nsh"), &nsh).unwrap();
        }
        assert_eq!(fs::read_to_string(root.join("installer-vdd.nsh")).unwrap().replace("\r\n", "\n"), nsh,
            "installer-vdd.nsh is stale: run with REMOTE_WRITE_INSTALLER_SCRIPT=1");
        // UTF-16 in base64, the PowerShell arguments and a long install path must fit Windows' 32767 characters.
        let script: usize = ps1.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("//"))
            .map(|l| l.len() + 1).sum::<usize>() + 300;
        assert!(script * 2 * 4 / 3 + 200 < 32767, "the script is too long for one command line");
    }

    #[test]
    fn installer_driver_hashes_match_the_bundled_files() {
        use sha2::{Digest, Sha256};
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let ps1 = fs::read_to_string(root.join("installer-vdd.ps1")).unwrap();
        let pinned: Vec<(String, String)> = ps1.lines().filter_map(|l| {
            let (name, hash) = l.trim().split_once(" = ")?;
            let (name, hash) = (name.strip_prefix('\'')?.strip_suffix('\'')?, hash.strip_prefix('\'')?.strip_suffix('\'')?);
            (hash.len() == 64).then(|| (name.to_owned(), hash.to_owned()))
        }).collect();
        let config: Value = serde_json::from_str(&fs::read_to_string(root.join("tauri.installer.conf.json")).unwrap()).unwrap();
        let bundled: Vec<(&String, &Value)> = config["bundle"]["resources"].as_object().unwrap().iter()
            .filter(|(_, to)| to.as_str().unwrap().starts_with("vdd/")).collect();
        assert_eq!(pinned.len(), 4);
        assert_eq!(bundled.len(), pinned.len(), "every bundled driver file is pinned");
        for (name, hash) in &pinned {
            let (from, _) = bundled.iter().find(|(_, to)| to.as_str() == Some(&format!("vdd/{name}"))).expect("bundled");
            assert!(from.starts_with("../../engine/backend/installer/drivers/vdd/"), "{from}");
            let bytes = fs::read(root.join(from)).unwrap();
            let actual: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02X}")).collect();
            assert_eq!(&actual, hash, "{name}");
        }
    }
}

pub fn driver_installed() -> bool { system().installed() }
