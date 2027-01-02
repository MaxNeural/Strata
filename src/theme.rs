//! Strata follows the Windows *app* color mode. Never write the system
//! preference or the settings of an embedded client.
use super::*;

pub(crate) fn stored_mode(value: &Value) -> Option<u8> {
    match value.as_u64() {
        Some(n @ 0..=2) => Some(n as u8),
        _ => match value.as_str()?.trim().to_ascii_lowercase().as_str() {
            "system" | "auto" => Some(0),
            "light" => Some(1),
            "dark" => Some(2),
            _ => None,
        },
    }
}

pub(crate) fn mode(value: &Value) -> u8 {
    stored_mode(value).unwrap_or(0)
}

// Keep one snapshot for the whole frame, including dialogs and the tray.
// Reading the registry in dark() made every redraw depend on it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Windows {
    Light,
    Dark,
    Unknown,
}

impl Default for Windows {
    fn default() -> Self {
        let mut value = 0u32;
        let mut bytes = size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").as_ptr(),
                w("AppsUseLightTheme").as_ptr(),
                RRF_RT_REG_DWORD,
                null_mut(),
                &mut value as *mut _ as _,
                &mut bytes,
            )
        };
        match (status, bytes, value) {
            (0, 4, 0) => Self::Dark,
            (0, 4, 1) => Self::Light,
            _ => Self::Unknown,
        }
    }
}

impl Windows {
    pub(crate) fn caption(self) -> &'static str {
        match self {
            Self::Dark => "Windows 应用 · 深色",
            Self::Light => "Windows 应用 · 浅色",
            Self::Unknown => "未读取到 Windows 外观",
        }
    }

    fn dark(self, selected: u8) -> bool {
        selected == 2 || selected == 0 && self == Self::Dark
    }

    fn update(&mut self, next: Self) -> bool {
        // A failed read during a transition must not flash a light frame.
        if next == Self::Unknown || *self == next {
            return false;
        }
        *self = next;
        true
    }
}

impl App {
    pub fn dark(&self) -> bool {
        self.extra
            .windows_theme
            .dark(mode(self.preference("theme")))
    }

    pub(crate) unsafe fn refresh_windows_theme(&mut self) {
        if !self.extra.windows_theme.update(Windows::default()) {
            return;
        }
        // In the settings sheet, always refresh the Windows status label,
        // including while a manual theme is being previewed.
        if self.page != 2 && mode(self.preference("theme")) != 0 {
            return;
        }
        self.extra.badge_backgrounds.clear();
        if !self.extra.edit.is_null() {
            self.sync_extra();
            InvalidateRect(self.extra.edit, null(), 1);
        }
        self.refresh();
        if !self.extra.fly.window.is_null() {
            self.paint_fly();
        }
    }
}

#[test]
fn missing_preferences_follow_the_system_and_saved_themes_keep_priority() {
    for v in [Value::Null, json!(0), json!(3), json!(-1), json!("auto")] {
        assert_eq!(mode(&v), 0);
        assert!(!Windows::Light.dark(mode(&v)));
        assert!(Windows::Dark.dark(mode(&v)));
    }
    for system in [Windows::Unknown, Windows::Light, Windows::Dark] {
        for v in [json!(1), json!("Light")] {
            assert!(!system.dark(mode(&v)));
        }
        for v in [json!(2), json!("Dark")] {
            assert!(system.dark(mode(&v)));
        }
    }
}

#[test]
fn repeated_notifications_and_failed_reads_preserve_the_last_valid_theme() {
    let mut system = Windows::Unknown;
    assert!(!system.dark(0));
    assert!(system.update(Windows::Dark));
    assert!(!system.update(Windows::Dark));
    assert!(!system.update(Windows::Unknown));
    assert!(system.dark(0));
    assert!(system.update(Windows::Light));
    assert!(!system.dark(0));
}
