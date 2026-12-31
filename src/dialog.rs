//! Keep the embedded window live behind native dialog surfaces. Only the
//! application's own controls are drawn to the dialog DC.
use super::*;
#[derive(Default)]
pub struct Surface {
    pub shade: HWND,
    pub sheet: HWND,
}
unsafe extern "system" fn panel(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    match m {
        WM_PAINT => {
            let mut ps = zeroed();
            BeginPaint(h, &mut ps);
            EndPaint(h, &ps);
            let host = GetParent(h);
            if !host.is_null() {
                PostMessageW(host, DRAW, 0, 0);
            }
            0
        }
        WM_ERASEBKGND => 1,
        _ => DefWindowProcW(h, m, a, b),
    }
}
impl Surface {
    unsafe fn create(&mut self, host: HWND) -> bool {
        if !self.shade.is_null() && !self.sheet.is_null() {
            return true;
        }
        let cls = w("Strata.Dialog");
        let hinst = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            hInstance: hinst,
            lpszClassName: cls.as_ptr(),
            lpfnWndProc: Some(panel),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..zeroed()
        };
        RegisterClassW(&wc);
        let shared = WS_CHILD | WS_CLIPSIBLINGS;
        const SS_BLACKRECT: u32 = 4;
        const SS_NOTIFY: u32 = 0x100;
        self.shade = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE,
            w("STATIC").as_ptr(),
            null(),
            shared | SS_BLACKRECT | SS_NOTIFY,
            0,
            0,
            1,
            1,
            host,
            null_mut(),
            hinst,
            null(),
        );
        self.sheet = CreateWindowExW(
            WS_EX_NOACTIVATE,
            cls.as_ptr(),
            null(),
            shared,
            0,
            0,
            1,
            1,
            host,
            null_mut(),
            hinst,
            null(),
        );
        if self.shade.is_null()
            || self.sheet.is_null()
            || SetLayeredWindowAttributes(self.shade, 0, 125, LWA_ALPHA) == 0
        {
            self.remove();
            return false;
        }
        true
    }
    pub unsafe fn remove(&mut self) {
        for h in [self.shade, self.sheet] {
            if !h.is_null() && IsWindow(h) != 0 {
                DestroyWindow(h);
            }
        }
        *self = Self::default();
    }
    pub unsafe fn input(&self, h: HWND, msg: &mut MSG) {
        if self.sheet.is_null() || (msg.hwnd != self.sheet && msg.hwnd != self.shade) {
            return;
        }
        if matches!(
            msg.message,
            WM_LBUTTONDOWN
                | WM_LBUTTONUP
                | WM_RBUTTONUP
                | WM_MOUSEMOVE
                | WM_MOUSEWHEEL
                | WM_MOUSELEAVE
        ) {
            if msg.message != WM_MOUSEWHEEL {
                let mut p = POINT {
                    x: msg.lParam as i16 as i32,
                    y: (msg.lParam >> 16) as i16 as i32,
                };
                MapWindowPoints(msg.hwnd, h, &mut p, 1);
                msg.lParam = ((p.y as u16 as isize) << 16) | p.x as u16 as isize;
            }
            msg.hwnd = h;
        }
    }
}
impl App {
    pub unsafe fn panel_box(&self) -> (i32, i32, i32, i32) {
        let (width, height) = self.size();
        let (ww, hh) = match self.page {
            1 => (
                400,
                218 + 60
                    * ((self.items.len() + self.list.len()).clamp(1, self.manage_slots()) as i32),
            ),
            2 => (440, self.preferences_height().min((height - 18).max(220))),
            3 => (432, 642.min(height - 16)),
            4 => (188, 222),
            _ => (400, 460),
        };
        let (x, y) = if self.page == 4 {
            (
                self.extra.menu.0.min(width - ww - 6).max(6),
                self.extra.menu.1.min(height - hh - 6).max(6),
            )
        } else {
            ((width - ww) / 2, (height - hh) / 2)
        };
        (x, y, ww, hh)
    }
    pub unsafe fn manage_slots(&self) -> usize {
        ((self.size().1 - 236) / 60).clamp(1, 6) as usize
    }
    pub unsafe fn use_surface(&mut self) -> bool {
        if self.page == 0 || self.items.is_empty() {
            self.extra.surface.remove();
            return false;
        }
        self.extra.surface.create(self.h)
    }
    pub unsafe fn position_surface(&self) {
        let window = &self.extra.surface;
        if window.sheet.is_null() || IsIconic(self.h) != 0 {
            return;
        }
        let (x, y, ww, hh) = self.panel_box();
        let d = self.dpi();
        let scale = |v| v * d / 96;
        let mut r = zeroed();
        GetClientRect(self.h, &mut r);
        let sw = scale(self.side());
        let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER;
        SetLayeredWindowAttributes(
            window.shade,
            0,
            if self.page == 4 { 1 } else { 125 },
            LWA_ALPHA,
        );
        SetWindowPos(
            window.shade,
            HWND_TOP,
            sw,
            0,
            (r.right - sw).max(1),
            r.bottom,
            flags,
        );
        let radius = scale(if self.page == 4 { 20 } else { 32 });
        let w = scale(x + ww) - scale(x);
        let h = scale(y + hh) - scale(y);
        let rg = CreateRoundRectRgn(0, 0, w + 1, h + 1, radius, radius);
        if !rg.is_null() && SetWindowRgn(window.sheet, rg, 0) == 0 {
            DeleteObject(rg);
        }
        SetWindowPos(window.sheet, HWND_TOP, scale(x), scale(y), w, h, flags);
        if !self.extra.edit.is_null() {
            SetWindowPos(
                self.extra.edit,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
    }
    pub unsafe fn draw_surface(&self, source: HDC) {
        let window = &self.extra.surface;
        if window.sheet.is_null() {
            return;
        }
        let (x, y, ww, hh) = self.panel_box();
        let d = self.dpi();
        let dc = GetDC(window.sheet);
        if !dc.is_null() {
            BitBlt(
                dc,
                0,
                0,
                ww * d / 96 + 1,
                hh * d / 96 + 1,
                source,
                x * d / 96,
                y * d / 96,
                SRCCOPY,
            );
            ReleaseDC(window.sheet, dc);
        }
    }
}
