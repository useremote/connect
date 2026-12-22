//! What Windows' accessibility settings ask of a window: high contrast, text size and reduced motion.

/// The system colors of a high contrast theme, as `#rrggbb`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contrast {
    pub window: String,
    pub window_text: String,
    pub highlight: String,
    pub highlight_text: String,
    pub gray_text: String,
    pub link: String,
}

impl Contrast {
    /// Every Kumo color token in terms of the system colors, for [`kumo::theme::set_system_colors`].
    pub fn tokens(&self) -> Vec<(String, String)> {
        let light = kumo::Theme::get(kumo::Mode::Light);
        let mut out: Vec<(String, String)> = light
            .semantic()
            .iter()
            .map(|(token, _)| {
                let (text, name) = match token.strip_prefix("text-color-kumo-") {
                    Some(name) => (true, name),
                    None => (false, token.strip_prefix("color-kumo-").unwrap_or(token)),
                };
                let color = if text {
                    match name {
                        "inactive" | "placeholder" => &self.gray_text,
                        "link" | "brand" => &self.link,
                        // On the contrast background, which is the window text color.
                        "inverse" => &self.window,
                        "badge-inverted" => &self.highlight_text,
                        _ => &self.window_text,
                    }
                } else if name.starts_with("shadow") {
                    return (token.to_string(), "transparent".to_string());
                } else if name.ends_with("-tint") || matches!(name, "base" | "canvas" | "elevated" | "recessed" | "control" | "tint" | "overlay" | "fill-hover") {
                    &self.window
                } else if matches!(name, "line" | "hairline" | "fill" | "contrast" | "arrow-edge" | "arrow-stroke") {
                    &self.window_text
                } else {
                    // Brand, focus and the filled status and badge colors.
                    &self.highlight
                };
                (token.to_string(), color.clone())
            })
            .collect();
        // Text on filled buttons.
        out.push(("color-white".into(), self.highlight_text.clone()));
        // Kumo's switch is drawn from the palette: on is highlighted, off is an outline with a solid thumb.
        for (palette, color) in [
            ("blue-600", &self.highlight),
            ("blue-500", &self.highlight),
            ("blue-300", &self.highlight_text),
            ("neutral-500", &self.highlight),
            ("neutral-400", &self.highlight_text),
            ("neutral-700", &self.window),
            ("neutral-600", &self.window_text),
            ("neutral-850", &self.window_text),
        ] {
            out.push((format!("color-{palette}"), color.clone()));
        }
        out
    }
}

#[cfg(windows)]
mod windows {
    use super::Contrast;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, pv: *mut core::ffi::c_void, win_ini: u32) -> i32;
        fn GetSysColor(index: i32) -> u32;
    }
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(key: isize, subkey: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut core::ffi::c_void, size: *mut u32) -> i32;
    }

    /// Windows' "Animation effects" setting: off means reduced motion.
    pub fn animations_enabled() -> bool {
        const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
        let mut on: i32 = 1;
        // SAFETY: the action writes one BOOL into `on`, which lives through the call.
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut on as *mut i32).cast(), 0) };
        on != 0
    }

    /// The high contrast colors while a contrast theme is on.
    pub fn high_contrast() -> Option<Contrast> {
        #[repr(C)]
        struct HighContrast {
            size: u32,
            flags: u32,
            scheme: *mut u16,
        }
        const SPI_GETHIGHCONTRAST: u32 = 0x42;
        const HCF_HIGHCONTRASTON: u32 = 1;
        let size = std::mem::size_of::<HighContrast>() as u32;
        let mut info = HighContrast { size, flags: 0, scheme: std::ptr::null_mut() };
        // SAFETY: the action fills the struct whose size it is given.
        let ok = unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, (&mut info as *mut HighContrast).cast(), 0) };
        if ok == 0 || info.flags & HCF_HIGHCONTRASTON == 0 {
            return None;
        }
        // SAFETY: reads a system color by index. COLORREF is 0x00BBGGRR.
        let color = |index| {
            let c = unsafe { GetSysColor(index) };
            format!("#{:02x}{:02x}{:02x}", c & 0xff, (c >> 8) & 0xff, (c >> 16) & 0xff)
        };
        Some(Contrast { window: color(5), window_text: color(8), highlight: color(13), highlight_text: color(14), gray_text: color(17), link: color(26) })
    }

    /// The "Text size" accessibility setting, 1.0 to 2.25.
    pub fn text_scale() -> f32 {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (key, value) = (wide("Software\\Microsoft\\Accessibility"), wide("TextScaleFactor"));
        let (mut percent, mut size) = (100u32, 4u32);
        const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;
        const RRF_RT_REG_DWORD: u32 = 0x10;
        // SAFETY: the names are NUL-terminated and `percent` holds the DWORD the flags allow.
        let status = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&mut percent as *mut u32).cast(), &mut size) };
        if status == 0 { percent.clamp(100, 225) as f32 / 100.0 } else { 1.0 }
    }
}

#[cfg(windows)]
pub use windows::{animations_enabled, high_contrast, text_scale};

#[cfg(not(windows))]
pub fn animations_enabled() -> bool {
    true
}
#[cfg(not(windows))]
pub fn high_contrast() -> Option<Contrast> {
    None
}
#[cfg(not(windows))]
pub fn text_scale() -> f32 {
    1.0
}
