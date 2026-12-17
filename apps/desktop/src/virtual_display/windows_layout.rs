use windows_sys::Win32::Graphics::Gdi::{CDS_TEST, DM_DISPLAYORIENTATION, DISPLAY_DEVICE_MIRRORING_DRIVER};

fn devices() -> Vec<(u32, bool, bool)> {
    let mut rows = Vec::new();
    for i in 0..256 {
        let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        // SAFETY: the display buffer is sized and owned for this call.
        if unsafe { EnumDisplayDevicesW(null(), i, &mut d, 0) } == 0 { break; }
        if d.StateFlags & DISPLAY_DEVICE_MIRRORING_DRIVER != 0 { continue; }
        if let Some(id) = text(&d.DeviceName).strip_prefix(r"\\.\DISPLAY").and_then(|s| s.parse().ok()) {
            rows.push((id, is_virtual(&d), d.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0));
        }
    }
    rows
}

fn active() -> Vec<Screen> {
    devices().into_iter().filter_map(|(id, virtualized, attached)| {
        if !attached { return None; }
        let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        let name = wide(&format!(r"\\.\DISPLAY{id}"));
        // SAFETY: current display settings populate the display member of the union.
        unsafe {
            if EnumDisplaySettingsW(name.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm) == 0 { return None; }
            let info = dm.Anonymous1.Anonymous2;
            Some(Screen { id, virtualized, x: info.dmPosition.x, y: info.dmPosition.y,
                rotation: info.dmDisplayOrientation, width: dm.dmPelsWidth, height: dm.dmPelsHeight,
                hz: dm.dmDisplayFrequency })
        }
    }).take(super::layout::MAX).collect()
}

fn set_screen(s: &Screen, flags: u32) -> i32 {
    let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    dm.dmFields = DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY | DM_DISPLAYORIENTATION;
    dm.dmPelsWidth = s.width;
    dm.dmPelsHeight = s.height;
    dm.dmDisplayFrequency = s.hz;
    dm.Anonymous1.Anonymous2.dmDisplayOrientation = s.rotation;
    dm.Anonymous1.Anonymous2.dmPosition = windows_sys::Win32::Foundation::POINTL { x:s.x, y:s.y };
    // SAFETY: device is from a fresh enumeration, name is terminated and dm is sized.
    unsafe { ChangeDisplaySettingsExW(wide(&s.device()).as_ptr(), &dm, std::ptr::null_mut(), flags, null()) }
}

fn arrange(rows: &[Screen], before: &[Screen]) -> Result<(), String> {
    for row in rows {
        let rc = set_screen(row, CDS_TEST);
        if rc != DISP_CHANGE_SUCCESSFUL { return Err(format!("Windows refused the mode for display {} ({rc}).", row.id)); }
    }
    let stage = CDS_UPDATEREGISTRY | CDS_NORESET;
    // SAFETY: null device and settings apply the previously staged display changes together.
    let commit = || unsafe { ChangeDisplaySettingsExW(null(), null(), std::ptr::null_mut(), 0, null()) };
    let rc = rows.iter().map(|row| set_screen(row, stage)).find(|rc| *rc != DISP_CHANGE_SUCCESSFUL).unwrap_or_else(commit);
    if rc != DISP_CHANGE_SUCCESSFUL {
        for row in before.iter().filter(|s| rows.iter().any(|r| r.id == s.id)) { set_screen(row, stage); }
        commit();
        return Err(format!("Windows refused the display layout ({rc})."));
    }
    Ok(())
}

fn change_layout(change: Change, saved: Mode) -> Result<(), String> {
    let before = active();
    change.validate(&before)?;
    let count = before.iter().filter(|s| s.virtualized).count();
    let spare = || devices().into_iter().find(|(_,v,on)| *v && !*on).map(|(id,_,_)| format!(r"\\.\DISPLAY{id}"));
    let allowed = || !crate::settings::locked() && (change.real_only(&before)
        || super::choices(super::DIR.get().map(std::path::PathBuf::as_path)).dashboard);
    if !allowed() { return Err("Display controls are off.".into()); }
    match &change {
        Change::Remove(id) => Windows.apply(&format!(r"\\.\DISPLAY{id}"), None),
        Change::Add => {
            if let Some(name) = spare() { return Windows.apply(&name, Some(saved)); }
            super::driver_settings::configure(count + 1, &[saved])?;
            for _ in 0..60 {
                std::thread::sleep(std::time::Duration::from_millis(200));
                if !allowed() { return Err("Display controls are off.".into()); }
                let now = active();
                if before.iter().any(|s| !now.iter().any(|r| r.id == s.id && r.virtualized == s.virtualized)) { continue; }
                if let Some(new) = now.iter().find(|s| s.virtualized && !before.iter().any(|r| r.id == s.id)) {
                    return Windows.apply(&new.device(), Some(saved));
                }
                if let Some(name) = spare() { return Windows.apply(&name, Some(saved)); }
            }
            Err("Windows did not start another virtual display.".into())
        }
        Change::Arrange(rows) => {
            let mut modes = Vec::new();
            for row in rows {
                let rc = set_screen(row, CDS_TEST);
                if rc == DISP_CHANGE_SUCCESSFUL { continue; }
                if !row.virtualized { return Err(format!("Windows refused that resolution or refresh rate ({rc}).")); }
                modes.push(row.mode());
            }
            if !modes.is_empty() {
                super::driver_settings::configure(count, &modes)?;
                for _ in 0..60 {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    if !allowed() { return Err("Display controls are off.".into()); }
                    let now = active();
                    if change.validate(&now).is_ok() && rows.iter().all(|s| set_screen(s, CDS_TEST) == DISP_CHANGE_SUCCESSFUL) {
                        return arrange(rows, &now);
                    }
                }
                return Err("Windows did not accept the custom virtual display mode.".into());
            }
            arrange(rows, &before)
        }
    }
}
