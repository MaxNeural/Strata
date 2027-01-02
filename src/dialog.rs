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
        // Keep opaque sheet pixels on their own composition surface. When
        // switching to a smaller page, Qt/Chromium may not repaint under
        // the translucent shade, leaving the previous page in the client.
        self.sheet = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_LAYERED,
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
            || SetLayeredWindowAttributes(self.sheet, 0, 255, LWA_ALPHA) == 0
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
    pub(super) unsafe fn panel_contains(&self, pt: POINT) -> bool {
        let (x, y, w, h) = self.panel_box();
        let d = self.dpi();
        (x * d / 96..(x + w) * d / 96).contains(&pt.x)
            && (y * d / 96..(y + h) * d / 96).contains(&pt.y)
    }
    pub(super) fn panel_pointer(&mut self, msg: u32, hit: Option<Action>) -> bool {
        // Releasing over another control (or a refreshed candidate with
        // the same row index) must never commit an unintended operation.
        match msg {
            WM_LBUTTONDOWN => self.extra.panel_press = hit,
            WM_LBUTTONUP => return self.extra.panel_press.take() == hit && hit.is_some(),
            _ => {}
        }
        true
    }
    pub(super) unsafe fn add_slots(&self) -> usize {
        ((self.size().1 - 16 - 472) / 60).clamp(1, 3) as usize
    }
    pub unsafe fn panel_box(&self) -> (i32, i32, i32, i32) {
        let (width, height) = self.size();
        let (ww, hh) = match self.page {
            1 => (
                400,
                218 + 60
                    * ((self.items.len() + self.list.len()).clamp(1, self.manage_slots()) as i32),
            ),
            2 => (440, self.preferences_height().min((height - 18).max(220))),
            3 => (
                432,
                (472 + 60 * self.list.len().clamp(1, self.add_slots()) as i32).min(height - 16),
            ),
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
        SetWindowPos(
            window.sheet,
            HWND_TOP,
            scale(x),
            scale(y),
            w,
            h,
            flags | SWP_NOCOPYBITS,
        );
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::test_app;

    #[test]
    fn switching_to_a_smaller_panel_keeps_the_sheet_separate_from_the_client() {
        unsafe {
            let mut app = test_app();
            assert!(app.extra.surface.create(app.h));
            let sheet = app.extra.surface.sheet;
            let mut first_height = 0;
            for page in [2, 1, 3, 2] {
                app.page = page;
                app.position_surface();
                let mut alpha = 0;
                let mut flags = 0;
                assert_ne!(
                    GetLayeredWindowAttributes(sheet, null_mut(), &mut alpha, &mut flags),
                    0
                );
                assert_eq!((alpha, flags & LWA_ALPHA), (255, LWA_ALPHA));
                let mut rect = zeroed();
                assert_ne!(GetClientRect(sheet, &mut rect), 0);
                let (_, y, _, h) = app.panel_box();
                let d = app.dpi();
                assert_eq!(rect.bottom, (y + h) * d / 96 - y * d / 96);
                if first_height == 0 {
                    first_height = rect.bottom;
                }
                if page == 1 {
                    assert!(rect.bottom < first_height);
                }
            }
            app.extra.surface.remove();
            app.cleanup();
            DestroyWindow(app.h);
        }
    }

    #[test]
    fn release_after_list_replacement_or_drag_does_not_choose_another_target() {
        unsafe {
            let mut app = test_app();
            app.page = 3;
            let attach = Some(Action::Attach(0));
            assert!(app.panel_pointer(WM_LBUTTONDOWN, attach));
            app.replace_list(Vec::new());
            assert!(!app.panel_pointer(WM_LBUTTONUP, attach));
            assert!(app.panel_pointer(WM_LBUTTONDOWN, attach));
            assert!(!app.panel_pointer(WM_LBUTTONUP, Some(Action::Dismiss)));
            assert!(app.panel_pointer(WM_LBUTTONDOWN, attach));
            assert!(!app.panel_pointer(WM_LBUTTONUP, None));
            assert!(!app.panel_pointer(WM_LBUTTONUP, attach));
            assert!(app.panel_pointer(WM_LBUTTONDOWN, attach));
            assert!(app.panel_pointer(WM_LBUTTONUP, attach));
            app.cleanup();
            DestroyWindow(app.h);
        }
    }

    #[test]
    fn add_panel_preserves_footer_and_disables_duplicate_launch_until_retry() {
        unsafe {
            let mut app = test_app();
            app.page = 3;
            for (width, height) in [(880, 640), (1080, 1872), (1280, 720), (2320, 1540)] {
                SetWindowPos(
                    app.h,
                    null_mut(),
                    0,
                    0,
                    width,
                    height,
                    SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
                );
                for count in [0, 1, 2, 4] {
                    app.list = (0..count)
                        .map(|i| Candidate {
                            h: null_mut(),
                            pid: 800 + i,
                            start: 0,
                            kind: 0,
                            name: String::new(),
                            exe: String::new(),
                        })
                        .collect();
                    app.extra.wait = Some((3, std::time::Instant::now()));
                    app.paint();
                    let (x, y, w, h) = app.panel_box();
                    let d = app.dpi();
                    let px = |v| v * d / 96;
                    assert!(x >= 0 && y >= 0 && px(x + w) <= width && px(y + h) <= height);
                    assert!(!app.panel_contains(POINT { x: 0, y: 0 }));
                    assert!(app.panel_contains(POINT {
                        x: px(x + 1),
                        y: px(y + 2)
                    }));
                    assert!(!app.hits.iter().any(|(_, a)| *a == Action::Platform(3)));
                    assert!(app.hits.iter().any(|(_, a)| *a == Action::CancelLaunch));
                    for (rect, a) in &app.hits {
                        if matches!(a, Action::Attach(_) | Action::Locate(_)) {
                            assert!(rect.bottom <= px(y + h - 84));
                        }
                    }
                }
            }
            app.extra.wait = Some((
                3,
                std::time::Instant::now() - std::time::Duration::from_secs(9),
            ));
            app.paint();
            assert!(app.hits.iter().any(|(_, a)| *a == Action::Platform(3)));
            app.cleanup();
            DestroyWindow(app.h);
        }
    }
}
