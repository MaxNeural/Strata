use super::*;
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::HWND as WH,
        System::Com::*,
        UI::{
            Shell::{ITaskbarList3, TaskbarList},
            WindowsAndMessaging::HICON as WI,
        },
    },
};

pub struct Apartment;
impl Apartment {
    pub unsafe fn enter() -> Option<Self> {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .ok()
            .map(|_| Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

#[derive(Default)]
pub struct Alerts {
    taskbar: Option<ITaskbarList3>,
    total: Option<u32>,
    unknown: bool,
    pub lit: bool,
    pub mark: HICON,
    ticks: u8,
    list: String,
}
impl Drop for Alerts {
    fn drop(&mut self) {
        unsafe {
            if !self.mark.is_null() {
                DestroyIcon(self.mark);
            }
        }
    }
}
// 5x7 white glyphs on a translucent, red circle. Windows scales this overlay
// independently from the main taskbar icon. CreateIcon takes the color
// scanlines in display order, unlike the DIB data stored in old ICO files.
const FONT: [[u8; 7]; 11] = [
    [14, 17, 19, 21, 25, 17, 14],
    [4, 12, 4, 4, 4, 4, 14],
    [14, 17, 1, 2, 4, 8, 31],
    [30, 1, 1, 14, 1, 1, 30],
    [2, 6, 10, 18, 31, 2, 2],
    [31, 16, 16, 30, 1, 1, 30],
    [14, 16, 16, 30, 17, 17, 14],
    [31, 1, 2, 4, 8, 8, 8],
    [14, 17, 17, 14, 17, 17, 14],
    [14, 17, 17, 15, 1, 1, 14],
    [0, 4, 4, 31, 4, 4, 0],
];
pub unsafe fn mark(n: u32) -> HICON {
    let mut px = [0u32; 32 * 32];
    let glyph = |x: i32, y: i32, off: i32, scale: i32, k: usize| {
        let x = x - off;
        let y = y - (32 - 7 * scale) / 2;
        x >= 0
            && y >= 0
            && x < 5 * scale
            && y < 7 * scale
            && FONT[k][(y / scale) as usize] & (16 >> (x / scale)) != 0
    };
    for y in 0i32..32 {
        for x in 0i32..32 {
            let d = (2 * x - 31).pow(2) + (2 * y - 31).pow(2);
            if d > 1000 {
                continue;
            }
            let white = if n == 0 {
                false
            } else if n > 9 {
                glyph(x, y, 5, 2, 9) || glyph(x, y, 17, 2, 10)
            } else {
                glyph(x, y, 9, 3, n as usize)
            };
            px[(y * 32 + x) as usize] = if white {
                0xffffffff
            } else if d >= 864 {
                let a = ((31.65 - (d as f32).sqrt()) * 127.5).clamp(0., 255.) as u32;
                (a << 24) | ((228 * a / 255) << 16) | ((33 * a / 255) << 8) | (70 * a / 255)
            } else {
                0xffe42146
            };
        }
    }
    CreateIcon(
        GetModuleHandleW(null()),
        32,
        32,
        1,
        32,
        [0u8; 128].as_ptr(),
        px.as_ptr() as _,
    )
}
impl App {
    pub fn unread_order(&self) -> Vec<usize> {
        let mut ids: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, v)| v.unread > 0)
            .map(|(i, _)| i)
            .collect();
        ids.sort_by_key(|i| std::cmp::Reverse(self.items[*i].unread));
        ids
    }
    pub fn amount(&self, i: usize) -> String {
        let v = &self.items[i];
        if v.watch.unknown && v.unread > 0 {
            "新消息".into()
        } else if v.unread >= 100 {
            "99+".into()
        } else {
            v.unread.to_string()
        }
    }
    pub unsafe fn alerts(&mut self, force: bool) {
        let total = self
            .items
            .iter()
            // A dot is stored with a non-zero sentinel for sorting and
            // filtering. It is not evidence of a single unread message.
            .filter(|v| !v.watch.unknown && v.watch.stale.is_none())
            .map(|v| v.unread)
            .fold(0u32, u32::saturating_add);
        let unknown = self.items.iter().any(|v| v.unread != 0 && v.watch.unknown);
        let list = self.unread_list();
        if !force
            && self.extra.alerts.total == Some(total)
            && self.extra.alerts.unknown == unknown
            && self.extra.alerts.list == list
        {
            return;
        }
        if !self.extra.fly.window.is_null() {
            self.hide_tip()
        }
        let data = &mut self.extra.alerts;
        data.list = list;
        if force {
            data.taskbar = None
        }
        if force || data.total != Some(total) || data.unknown != unknown {
            let old = data.mark;
            data.mark = if total == 0 && !unknown {
                null_mut()
            } else {
                mark(total)
            };
            data.unknown = unknown;
            data.lit = total > 0 || unknown;
            data.ticks = 0;
            if data.taskbar.is_none() {
                if let Ok(tb) =
                    CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
                {
                    if tb.HrInit().is_ok() {
                        data.taskbar = Some(tb)
                    }
                }
            }
            let desc = w(&match (total, unknown) {
                (0, false) => String::new(),
                (0, true) => "有新消息，数量待确认".into(),
                (n, true) => format!("已确认 {n} 条未读，另有新消息"),
                (n, false) => format!("{n} 条未读消息"),
            });
            if let Some(tb) = &data.taskbar {
                let _ = tb.SetOverlayIcon(WH(self.h), WI(data.mark), PCWSTR(desc.as_ptr()));
            }
            data.total = Some(total);
            if !old.is_null() {
                DestroyIcon(old);
            }
        }
        if self.tray {
            self.notify(NIM_MODIFY);
        }
    }
    pub unsafe fn pulse(&mut self) {
        let alerts = &mut self.extra.alerts;
        if !self.tray || alerts.mark.is_null() {
            return;
        }
        alerts.ticks += 1;
        if alerts.ticks >= 6 {
            alerts.ticks = 0;
            alerts.lit = !alerts.lit;
            self.notify(NIM_MODIFY);
        }
    }
}

#[test]
fn confirmed_totals_do_not_count_a_dot_and_disable_clears_overlay() {
    unsafe {
        let mut app = tests::test_app();
        let (_first, mut a) = tests::spawn(242);
        let (_second, mut b) = tests::spawn(243);
        a.kind = 0;
        b.kind = 4;
        app.choose(a);
        app.choose(b);
        app.cfg["badge"] = json!(true);
        app.items[0].unread = 12;
        app.items[1].unread = 1;
        app.items[1].watch.unknown = true;
        app.alerts(false);
        let mixed = app.extra.alerts.total;
        app.items[0].unread = 0;
        app.alerts(false);
        let only_dot = (
            app.extra.alerts.total,
            app.extra.alerts.unknown,
            !app.extra.alerts.mark.is_null(),
        );
        app.action(Action::Unread);
        let cleared = (
            app.extra.alerts.total,
            app.extra.alerts.unknown,
            app.extra.alerts.mark.is_null(),
        );
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
        assert_eq!(
            (mixed, only_dot, cleared),
            (Some(12), (Some(0), true, true), (Some(0), false, true))
        );
    }
}

#[test]
fn taskbar_digits_are_upright_in_the_windows_icon() {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        assert!(!dc.is_null());
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as _;
        info.bmiHeader.biWidth = 32;
        info.bmiHeader.biHeight = -32;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biPlanes = 1;
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        assert!(!bmp.is_null());
        let old = SelectObject(dc, bmp);
        for n in [0, 1, 2, 6, 9, 10, 100] {
            let icon = mark(n);
            assert!(!icon.is_null());
            assert_ne!(
                DrawIconEx(dc, 0, 0, icon, 32, 32, 0, null_mut(), DI_NORMAL),
                0
            );
            GdiFlush();
            let pixels = std::slice::from_raw_parts(bits as *const u32, 1024);
            if n == 0 {
                assert!(pixels.iter().all(|p| p & 0xffffff != 0xffffff));
                assert!(pixels[16 * 32 + 16] >> 24 != 0);
                DestroyIcon(icon);
                continue;
            }
            let glyphs = if n > 9 {
                vec![(9, 5, 2), (10, 17, 2)]
            } else {
                vec![(n as usize, 9, 3)]
            };
            for (digit, x, scale) in glyphs {
                for (row, expected) in FONT[digit].iter().copied().enumerate() {
                    let at = (32 - 7 * scale) / 2 + row * scale + scale / 2;
                    let value = (0..5).fold(0u8, |a, col| {
                        (a << 1)
                            | u8::from(pixels[at * 32 + x + col * scale + scale / 2] & 0xff > 205)
                    });
                    assert_eq!(value, expected, "n={n}, row={row}");
                }
            }
            DestroyIcon(icon);
        }
        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
    }
}
