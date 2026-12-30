use super::*;
#[derive(Default)]
pub struct Flyout {
    pub window: HWND,
    pub rows: Vec<usize>,
    pub offset: usize,
    pub cap: usize,
    pub hover: Option<usize>,
    pub dpi: i32,
    anchor: Anchor,
    leave: u8,
}
impl Default for Anchor {
    fn default() -> Self {
        Self(POINT { x: 0, y: 0 })
    }
}
struct Anchor(POINT);
unsafe extern "system" fn fly_proc(h: HWND, msg: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as _,
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = zeroed();
            BeginPaint(h, &mut ps);
            EndPaint(h, &ps);
            let main = GetWindowLongPtrW(h, GWLP_USERDATA) as HWND;
            if !main.is_null() {
                PostMessageW(main, FLY_DRAW, 0, 0);
            }
            0
        }
        _ => DefWindowProcW(h, msg, a, b),
    }
}
impl App {
    pub fn unread_list(&self) -> String {
        let mut s = String::from(TITLE);
        for i in self.unread_order() {
            s.push_str(&format!("\n{}   {}", self.account(i), self.amount(i)));
        }
        s
    }
    pub unsafe fn hide_tip(&mut self) {
        let f = std::mem::take(&mut self.extra.fly);
        if !f.window.is_null() {
            DestroyWindow(f.window);
        }
    }
    pub unsafe fn tray_hover(&mut self) {
        if !self.extra.fly.window.is_null() {
            return;
        }
        let rows = self.unread_order();
        if rows.is_empty() {
            return;
        }
        let mut p = zeroed();
        GetCursorPos(&mut p);
        let mut m: MONITORINFO = zeroed();
        m.cbSize = size_of::<MONITORINFO>() as _;
        let monitor = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(monitor, &mut m) == 0 {
            return;
        }
        let (mut dx, mut dy) = (0, 0);
        let d = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) == 0 {
            dx.max(96) as i32
        } else {
            self.dpi()
        };
        let cap = rows
            .len()
            .min(((m.rcWork.bottom - m.rcWork.top - 40) * 96 / d / 44).clamp(1, 12) as usize);
        let width = 238 * d / 96;
        let height = (cap as i32 * 44 + 12) * d / 96;
        let x = (p.x - width / 2)
            .min(m.rcWork.right - width)
            .max(m.rcWork.left);
        let y = if p.y - height - 8 < m.rcWork.top {
            p.y + 12
        } else {
            p.y - height - 8
        };
        let y = y.min(m.rcWork.bottom - height).max(m.rcWork.top);
        let class = w("Strata.Unread.01");
        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(fly_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_HAND),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        RegisterClassW(&wc);
        let popup = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            class.as_ptr(),
            null(),
            WS_POPUP,
            x,
            y,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if popup.is_null() {
            self.extra.native_tip = true;
            self.notify(NIM_MODIFY);
            return;
        }
        if self.extra.native_tip {
            self.extra.native_tip = false;
            self.notify(NIM_MODIFY);
        }
        SetWindowLongPtrW(popup, GWLP_USERDATA, self.h as _);
        let round = CreateRoundRectRgn(0, 0, width + 1, height + 1, 24 * d / 96, 24 * d / 96);
        if SetWindowRgn(popup, round, 0) == 0 {
            DeleteObject(round);
        }
        self.extra.fly = Flyout {
            window: popup,
            rows,
            cap,
            dpi: d,
            anchor: Anchor(p),
            ..Default::default()
        };
        ShowWindow(popup, SW_SHOWNOACTIVATE);
        self.paint_fly();
    }
    pub unsafe fn fly_timer(&mut self) {
        let f = &mut self.extra.fly;
        if f.window.is_null() {
            return;
        }
        // The popup is NOACTIVATE. Do not reserve Esc globally for a hover.
        if GetAsyncKeyState(VK_ESCAPE as i32) < 0 {
            self.hide_tip();
            return;
        }
        let mut p = zeroed();
        GetCursorPos(&mut p);
        let mut rect = zeroed();
        GetWindowRect(f.window, &mut rect);
        if PtInRect(&rect, p) != 0
            || ((p.x - f.anchor.0.x).abs() < 24 && (p.y - f.anchor.0.y).abs() < 24)
        {
            f.leave = 0
        } else {
            f.leave += 1;
            if f.leave >= 5 {
                self.hide_tip()
            }
        }
    }
    pub unsafe fn fly_click(&mut self, m: &MSG) -> bool {
        let f = &mut self.extra.fly;
        if f.window.is_null() || m.hwnd != f.window {
            return false;
        }
        let y = (m.lParam >> 16) as i16 as i32 * 96 / f.dpi - 6;
        let row = (y >= 0 && y < 44 * f.cap as i32).then(|| f.offset + (y / 44) as usize);
        match m.message {
            WM_MOUSEWHEEL => {
                if (m.wParam >> 16) as i16 > 0 {
                    f.offset = f.offset.saturating_sub(1)
                } else {
                    f.offset = (f.offset + 1).min(f.rows.len().saturating_sub(f.cap))
                }
                self.paint_fly();
                true
            }
            WM_MOUSEMOVE => {
                if row != f.hover {
                    f.hover = row;
                    self.paint_fly()
                }
                true
            }
            WM_LBUTTONUP => {
                if let Some(i) = row.and_then(|k| f.rows.get(k)).copied() {
                    self.hide_tip();
                    self.unread_target(i)
                }
                true
            }
            _ => false,
        }
    }
    pub unsafe fn unread_target(&mut self, i: usize) {
        if i >= self.items.len() {
            return;
        }
        self.show();
        self.scroll = i;
        self.action(Action::Select(i));
        if self.items[i].unread > 0 {
            self.open_visible(i);
        }
    }
    pub unsafe fn tray_click(&mut self) {
        self.hide_tip();
        if let Some(i) = self.unread_order().first() {
            self.unread_target(*i)
        } else {
            self.show();
            self.layout(true)
        }
    }
}
