use super::*;
use serde::{Deserialize, Serialize};
pub const DPI_PENDING: *const u16 = windows_sys::core::w!("Strata.DpiPending");
pub fn scale_for(width: i32, height: i32, system: i32) -> i32 {
    if width <= 0 || height <= 0 {
        return system;
    }
    system
        .min((width * 96 / 880).max(64))
        .min((height * 96 / 640).max(64))
}
pub unsafe fn layout_scale(h: HWND) -> i32 {
    let mut rect = zeroed();
    GetClientRect(h, &mut rect);
    scale_for(rect.right, rect.bottom, GetDpiForWindow(h).max(96) as i32)
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub max: bool,
}
impl Bounds {
    pub fn fit(self, a: RECT, d: i32) -> Self {
        let sw = (a.right - a.left).max(1);
        let sh = (a.bottom - a.top).max(1);
        let width = self.width.clamp((880 * d / 96).min(sw), sw);
        let height = self.height.clamp((640 * d / 96).min(sh), sh);
        Self {
            x: self.x.clamp(a.left, a.right - width),
            y: self.y.clamp(a.top, a.bottom - height),
            width,
            height,
            max: self.max,
        }
    }
    pub unsafe fn from_cfg(cfg: &Value, a: RECT, d: i32) -> Self {
        let base = Self {
            x: (a.left + a.right - 1160 * d / 96) / 2,
            y: (a.top + a.bottom - 770 * d / 96) / 2,
            width: 1160 * d / 96,
            height: 770 * d / 96,
            max: false,
        };
        let Ok(p) = serde_json::from_value::<Self>(cfg["bounds"].clone()) else {
            return base.fit(a, d);
        };
        let mut m: MONITORINFO = zeroed();
        m.cbSize = size_of::<MONITORINFO>() as _;
        let mon = MonitorFromPoint(
            POINT {
                x: p.x.saturating_add(p.width / 2),
                y: p.y.saturating_add(p.height / 2),
            },
            MONITOR_DEFAULTTONEAREST,
        );
        if GetMonitorInfoW(mon, &mut m) == 0 {
            return base.fit(a, d);
        }
        let (mut x, mut y) = (0, 0);
        let dpi = if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut x, &mut y) == 0 {
            x as i32
        } else {
            d
        };
        p.fit(m.rcWork, dpi)
    }
}
impl App {
    pub(super) unsafe fn finish_native_move(&mut self) {
        let interrupted = self.extra.motion.active;
        if interrupted {
            KillTimer(self.h, motion::RESIZE_TIMER);
            self.extra.motion.end();
        }
        if !self.settle_display() && interrupted {
            self.place_windows(false, true);
        }
    }

    // Run outside the synchronous DPI callback. During the gesture the
    // suggested rect must follow the pointer freely across monitor edges.
    // Only after release constrain a restored window to its new work area.
    pub(super) unsafe fn settle_display(&mut self) -> bool {
        let h = self.h;
        if self.extra.motion.active
            || GetPropW(h, DPI_PENDING).is_null()
            || self.extra.presence.hidden.is_some()
            || IsIconic(h) != 0
            || IsWindowVisible(h) == 0
        {
            return false;
        }
        RemovePropW(h, DPI_PENDING);
        if IsZoomed(h) == 0 {
            let mut r: RECT = zeroed();
            let mut m: MONITORINFO = zeroed();
            m.cbSize = size_of::<MONITORINFO>() as _;
            if GetWindowRect(h, &mut r) != 0
                && GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m) != 0
            {
                let now = Bounds {
                    x: r.left,
                    y: r.top,
                    width: r.right - r.left,
                    height: r.bottom - r.top,
                    max: false,
                };
                let fit = now.fit(m.rcWork, GetDpiForWindow(h).max(96) as i32);
                if fit != now {
                    SetWindowPos(
                        h,
                        null_mut(),
                        fit.x,
                        fit.y,
                        fit.width,
                        fit.height,
                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
                    );
                }
            }
        }
        self.extra.motion.invalidate();
        self.extra.badge_backgrounds.clear();
        self.sync_extra();
        self.place_windows(false, true);
        self.remember();
        true
    }

    pub unsafe fn remember(&mut self) {
        if IsIconic(self.h) != 0 || IsWindow(self.h) == 0 {
            return;
        }
        let mut r: RECT = zeroed();
        if GetWindowRect(self.h, &mut r) == 0 {
            return;
        }
        let mut current = Bounds {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
            max: false,
        };
        if IsZoomed(self.h) != 0 {
            if let Ok(prev) = serde_json::from_value(self.cfg["bounds"].clone()) {
                current = prev
            }
            current.max = true;
        }
        let value = json!(current);
        if self.cfg["bounds"] != value {
            self.cfg["bounds"] = value;
            self.save()
        }
    }
}
pub unsafe fn limit(h: HWND, info: &mut MINMAXINFO) {
    let d = GetDpiForWindow(h).max(96) as i32;
    let mut m: MONITORINFO = zeroed();
    m.cbSize = size_of::<MONITORINFO>() as _;
    if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m) == 0 {
        return;
    }
    let width = m.rcWork.right - m.rcWork.left;
    let height = m.rcWork.bottom - m.rcWork.top;
    info.ptMaxPosition = POINT {
        x: m.rcWork.left - m.rcMonitor.left,
        y: m.rcWork.top - m.rcMonitor.top,
    };
    info.ptMaxSize = POINT {
        x: width,
        y: height,
    };
    info.ptMinTrackSize = POINT {
        x: (880 * d / 96).min(width),
        y: (640 * d / 96).min(height),
    };
}
#[test]
fn portrait_work_area_keeps_negative_origin_and_limits_width() {
    let work = RECT {
        left: -1080,
        top: 584,
        right: 0,
        bottom: 2456,
    };
    let moved = Bounds {
        x: -1059,
        y: 1039,
        width: 1281,
        height: 830,
        max: false,
    };
    let fit = moved.fit(work, 96);
    assert_eq!(
        (fit.x, fit.y, fit.width, fit.height),
        (-1080, 1039, 1080, 830)
    );
    assert_eq!(fit.fit(work, 96), fit);
    assert_eq!(fit.width - sidebar::WIDE, 864);
}
#[test]
fn position_after_monitor_removal() {
    let b = Bounds {
        x: -1536,
        y: 560,
        width: 1480,
        height: 960,
        max: true,
    };
    let a = RECT {
        left: 0,
        top: 0,
        right: 1280,
        bottom: 720,
    };
    assert_eq!(
        b.fit(a, 144),
        Bounds {
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
            max: true
        }
    );
    let a = RECT {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 1040,
    };
    assert_eq!(b.fit(a, 120).x, -1536);
}
#[test]
fn common_scales_keep_the_native_rail_inside_its_client() {
    for dpi in [96, 120, 144, 192] {
        for (x, y) in [(-1992, 0), (0, -768), (241, 115)] {
            let a = RECT {
                left: x,
                top: y,
                right: x + 1475 * dpi / 96,
                bottom: y + 905 * dpi / 96,
            };
            let b = Bounds::fit(
                Bounds {
                    x,
                    y,
                    width: 1160 * dpi / 96,
                    height: 770 * dpi / 96,
                    max: false,
                },
                a,
                dpi,
            );
            assert_eq!(scale_for(b.width, b.height, dpi), dpi);
            for side in [sidebar::NARROW, sidebar::WIDE] {
                for k in PLATFORMS {
                    let left = b.x + side * dpi / 96;
                    let top = b.y + chrome::frame_top(k, dpi);
                    let height = b.height - chrome::frame_top(k, dpi);
                    let width = b.width - side * dpi / 96;
                    assert!(left > b.x && top >= b.y && width >= 944 * dpi / 96);
                    assert_eq!(
                        (left + width, top + height),
                        (b.x + b.width, b.y + b.height)
                    );
                }
            }
        }
    }
}
#[test]
fn fit_small_work_areas() {
    for (w, h, d) in [
        (1366, 710, 144),
        (1280, 644, 144),
        (1600, 842, 192),
        (800, 600, 96),
        (2320, 1540, 192),
    ] {
        let s = scale_for(w, h, d);
        assert!(w * 96 / s >= 880 && h * 96 / s >= 640 && s <= d);
    }
    assert_eq!(scale_for(2320, 1540, 192), 192);
}

impl App {
    // The borderless client area fills the outer window. Clip the HWND itself
    // so the desktop, rather than a painted rectangle, shows at all four tips.
    pub unsafe fn sync_corners(&mut self) {
        if IsIconic(self.h) != 0 {
            return;
        }
        let mut r: RECT = zeroed();
        if GetWindowRect(self.h, &mut r) == 0 {
            return;
        }
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        if width < 2 || height < 2 {
            return;
        }
        let radius = if IsZoomed(self.h) != 0 {
            0
        } else {
            (18 * self.dpi() + 48) / 96
        };
        let key = (width, height, radius);
        if self.extra.last_outline == Some(key) {
            return;
        }
        self.extra.last_outline = Some(key);
        let region = if radius == 0 {
            null_mut()
        } else {
            CreateRoundRectRgn(0, 0, width + 1, height + 1, 2 * radius, 2 * radius)
        };
        if radius != 0 && region.is_null() {
            self.extra.last_outline = None;
            return;
        }
        if SetWindowRgn(self.h, region, i32::from(!self.extra.motion.active)) == 0 {
            if !region.is_null() {
                DeleteObject(region);
            }
            self.extra.last_outline = None;
        }
    }
}
