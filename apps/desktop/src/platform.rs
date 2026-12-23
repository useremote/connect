use serde::Serialize;
use std::{sync::LazyLock, time::Instant};

static STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Starts the app uptime clock. Call once at launch.
pub fn mark_started() {
    LazyLock::force(&STARTED);
}

/// Seconds since this app started.
pub fn app_uptime() -> u64 {
    STARTED.elapsed().as_secs()
}

#[derive(Serialize, Default)]
pub struct Stats {
    /// Seconds since Windows started, not this app or the engine.
    pub uptime: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<u32>,
}

#[derive(Serialize)]
pub struct Monitor {
    #[serde(skip)]
    pub device: String,
    id: usize,
    name: String,
    hdr: bool,
    primary: bool,
}

/// This computer's load for Home in the window, in percent, and how long Windows has run in seconds.
pub fn health() -> serde_json::Value {
    let s = stats();
    serde_json::json!({ "cpu": s.cpu, "memory": s.memory, "disk": disk(), "uptime": s.uptime })
}

/// How full the drive with Windows on it is.
#[cfg(windows)]
fn disk() -> Option<u64> {
    use windows_sys::Win32::{Storage::FileSystem::GetDiskFreeSpaceExW, System::SystemInformation::GetWindowsDirectoryW};
    let mut dir = [0u16; 512];
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: the buffer's length is passed and Windows ends the path with a null; the out values live through the call.
    unsafe {
        let n = GetWindowsDirectoryW(dir.as_mut_ptr(), dir.len() as u32) as usize;
        if n == 0 || n >= dir.len() || GetDiskFreeSpaceExW(dir.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) == 0 {
            return None;
        }
    }
    (100 * total.saturating_sub(free)).checked_div(total)
}

#[cfg(not(windows))]
fn disk() -> Option<u64> {
    None
}

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use super::*;
    use std::{mem::size_of, ptr::null_mut, sync::Mutex};
    use windows::Win32::Graphics::Dxgi::*;
    use windows_sys::{
        Win32::{
            Foundation::{ERROR_FILE_NOT_FOUND, FILETIME},
            System::{Registry::*, SystemInformation::*, Threading::GetSystemTimes},
        },
        core::w,
    };

    fn cpu() -> Option<u64> {
        // Polling the window and sending health can coincide. Share a recent
        // reading instead of measuring over a fraction of a scheduler tick.
        struct Sample {
            when: std::time::Instant,
            total: u64,
            idle: u64,
            percent: Option<u64>,
        }
        static LAST: Mutex<Option<Sample>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap();
        if let Some(sample) = last.as_ref().filter(|s| s.when.elapsed().as_millis() < 200) {
            return sample.percent;
        }
        let (mut idle, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        // SAFETY: these three FILETIMEs are writable for the call.
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return None;
        }
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        // Kernel includes idle. Only the differences between samples measure load.
        let total = ticks(kernel) + ticks(user);
        let idle = ticks(idle);
        let percent = last.as_ref().and_then(|before| {
            let delta = total.checked_sub(before.total)?;
            (100 * delta.saturating_sub(idle.checked_sub(before.idle)?)).checked_div(delta)
        });
        *last = Some(Sample {
            when: std::time::Instant::now(),
            total,
            idle,
            percent,
        });
        percent
    }

    pub fn stats() -> Stats {
        let mut mem = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: mem has the size required by GlobalMemoryStatusEx.
        unsafe {
            Stats {
                uptime: GetTickCount64() / 1000,
                cpu: cpu(),
                memory: (GlobalMemoryStatusEx(&mut mem) != 0).then_some(mem.dwMemoryLoad),
            }
        }
    }

    // Mirror WindowsProbe.cpp::enumerate. The engine uses dense, zero-based
    // DXGI indices, not the numbers Windows shows in Display settings.
    pub fn monitors() -> Vec<Monitor> {
        let mut result = Vec::new();
        // SAFETY: the factory, adapters and outputs are owned COM references
        // used synchronously here. No handles outlive their owners.
        unsafe {
            let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
                return result;
            };
            for i in 0.. {
                let Ok(adapter) = factory.EnumAdapters1(i) else {
                    break;
                };
                let Ok(desc) = adapter.GetDesc1() else {
                    continue;
                };
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                    continue;
                }
                for j in 0.. {
                    let Ok(output) = adapter.EnumOutputs(j) else {
                        break;
                    };
                    let Ok(display) = output.GetDesc() else {
                        continue;
                    };
                    if !display.AttachedToDesktop.as_bool() {
                        continue;
                    }
                    let id = result.len();
                    let r = display.DesktopCoordinates;
                    let name = format!(
                        "Display {} ({} × {})",
                        id + 1,
                        r.right - r.left,
                        r.bottom - r.top
                    );
                    let device = String::from_utf16_lossy(display.DeviceName.split(|c| *c == 0).next().unwrap_or_default());
                    use windows::core::Interface;
                    use windows::Win32::Graphics::{Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,
                        Gdi::{GetMonitorInfoW, MONITORINFO}};
                    use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
                    let hdr = output.cast::<IDXGIOutput6>().ok().and_then(|o| o.GetDesc1().ok())
                        .is_some_and(|color| color.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020);
                    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                    let primary = GetMonitorInfoW(display.Monitor, &mut info).as_bool() && info.dwFlags & MONITORINFOF_PRIMARY != 0;
                    result.push(Monitor { id, name, device, hdr, primary });
                }
            }
        }
        result
    }

    fn registry_text(key: *const u16, value: *const u16) -> Option<String> {
        let mut buf = [0u16; 256];
        let mut bytes = size_of::<[u16; 256]>() as u32;
        // SAFETY: NUL-terminated names and a bounded output buffer whose size is passed in bytes.
        let result = unsafe {
            RegGetValueW(HKEY_LOCAL_MACHINE, key, value, RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr().cast(), &mut bytes)
        };
        if result != 0 {
            return None;
        }
        let text = String::from_utf16_lossy(&buf[..(bytes as usize / 2).min(buf.len())]);
        let text = text.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// Query stable hardware descriptions once, outside the per-frame path.
    pub fn hardware() -> &'static serde_json::Value {
        static INFO: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
        INFO.get_or_init(|| {
            let processor = registry_text(w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"), w!("ProcessorNameString"));
            let mut mem = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            let mut adapters = Vec::new();
            // SAFETY: initialized status buffer and thread-local owned DXGI references.
            let ram = unsafe {
                if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
                    for i in 0..8 {
                        let Ok(adapter) = factory.EnumAdapters1(i) else { break };
                        let Ok(desc) = adapter.GetDesc1() else { continue };
                        if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 {
                            adapters.push(String::from_utf16_lossy(&desc.Description).trim_end_matches('\0').to_owned());
                        }
                    }
                }
                (GlobalMemoryStatusEx(&mut mem) != 0).then_some(mem.ullTotalPhys / 1048576)
            };
            serde_json::json!({"processor": processor, "graphics": adapters.join(", "), "ramMiB": ram, "engine": crate::engine_version()})
        })
    }

    pub fn windows_build() -> u32 {
        const KEY: *const u16 = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
        registry_text(KEY, w!("CurrentBuildNumber")).and_then(|b| b.parse().ok()).unwrap_or(0)
    }

    /// The Windows edition and release, such as "Windows 11 Pro 24H2". None when Windows doesn't say.
    pub fn os_name() -> Option<String> {
        static NAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        NAME.get_or_init(|| {
            const KEY: *const u16 = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
            let product = registry_text(KEY, w!("ProductName"))?;
            let build = windows_build();
            // Windows 11 still names itself Windows 10 here. Build 22000 was its first release.
            let product = if build >= 22000 { product.replacen("Windows 10", "Windows 11", 1) } else { product };
            Some(match registry_text(KEY, w!("DisplayVersion")) {
                Some(release) => format!("{product} {release}"),
                None => product,
            })
        })
        .clone()
    }

    const RUN: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    /// The Run value's name. One entry, whichever release channel the app follows.
    fn entry() -> Vec<u16> {
        "Remote".encode_utf16().chain([0]).collect()
    }

    /// The Run value: the quoted path and MINIMIZED_ARG, so Remote starts in the notification area. Earlier versions
    /// could leave the argument out.
    fn run_value(path: &std::ffi::OsStr, minimized: bool) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        let arg = format!(" {}", crate::MINIMIZED_ARG);
        [34].into_iter()
            .chain(path.encode_wide())
            .chain([34])
            .chain(if minimized { arg.encode_utf16().collect() } else { Vec::new() })
            .chain([0])
            .collect()
    }

    fn command() -> Result<Vec<u16>, String> {
        let path = std::env::current_exe().map_err(|_| "Cannot locate Remote Connect.")?;
        let command = run_value(path.as_os_str(), true);
        if command.len() > 260 {
            return Err("The path to Remote Connect is too long for Windows startup.".into());
        }
        Ok(command)
    }

    /// Which of this app's two Run values a stored one is. None for anything else, such as another copy's path.
    fn mode_of(actual: &[u16], path: &std::ffi::OsStr) -> Option<bool> {
        [false, true].into_iter().find(|&minimized| actual == run_value(path, minimized).as_slice())
    }

    /// Some(minimized) while Remote starts with Windows, None otherwise.
    pub fn startup_mode() -> Option<bool> {
        let path = std::env::current_exe().ok()?;
        let mut actual = [0u16; 260];
        let mut bytes = size_of::<[u16; 260]>() as u32;
        // SAFETY: fixed NUL-terminated key names and a bounded output buffer.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                RUN,
                entry().as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                actual.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if result != 0 {
            return None;
        }
        mode_of(actual.get(..bytes as usize / 2)?, path.as_os_str())
    }

    pub fn set_startup(enabled: bool) -> Result<(), String> {
        // SAFETY: key names and the quoted path are NUL-terminated. Registry
        // APIs copy the value before returning.
        let error = unsafe {
            if enabled {
                let value = command()?;
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    RUN,
                    entry().as_ptr(),
                    REG_SZ,
                    value.as_ptr().cast(),
                    (value.len() * 2) as u32,
                )
            } else {
                RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, entry().as_ptr())
            }
        };
        if error == 0 || (!enabled && error == ERROR_FILE_NOT_FOUND) {
            Ok(())
        } else {
            Err(format!(
                "Windows could not change startup settings ({error})."
            ))
        }
    }

    /// Pure: never reads or writes the real Run key.
    #[test]
    fn run_values_round_trip() {
        let path = std::ffi::OsStr::new(r"C:\Users\A B\AppData\Local\Remote\Remote.exe");
        let plain = run_value(path, false);
        let quiet = run_value(path, true);
        assert_eq!(String::from_utf16_lossy(&plain), "\"C:\\Users\\A B\\AppData\\Local\\Remote\\Remote.exe\"\0");
        assert!(String::from_utf16_lossy(&quiet).ends_with("Remote.exe\" --minimized\0"));
        assert_eq!(mode_of(&plain, path), Some(false), "values from earlier versions still count");
        assert_eq!(mode_of(&quiet, path), Some(true));
        assert_eq!(mode_of(&run_value(std::ffi::OsStr::new(r"C:\Other\Remote.exe"), false), path), None);
    }

    #[test]
    fn native_health() {
        let _ = stats();
        std::thread::sleep(std::time::Duration::from_millis(250));
        let s = stats();
        assert!(s.cpu.is_some_and(|n| n <= 100));
        assert!(s.memory.is_some_and(|n| n <= 100));
        assert!(os_name().is_some_and(|name| name.starts_with("Windows")));
        let screens = monitors();
        assert!(
            screens
                .iter()
                .enumerate()
                .all(|(id, m)| id == m.id && !m.name.is_empty())
        );
        println!("{} displays detected", screens.len());
    }
}

#[cfg(not(windows))]
pub fn startup_mode() -> Option<bool> {
    None
}
#[cfg(not(windows))]
pub fn set_startup(_: bool) -> Result<(), String> {
    Err("Startup is available on Windows only.".into())
}
#[cfg(not(windows))]
pub fn stats() -> Stats {
    Stats::default()
}
#[cfg(not(windows))]
pub fn os_name() -> Option<String> {
    None
}
#[cfg(not(windows))]
pub fn monitors() -> Vec<Monitor> {
    vec![]
}
