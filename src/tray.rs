use super::*;
#[cfg(test)]
mod checks;

// Measurements in DIPs. Paint, scroll, hit testing and previews all use
// the same row and footer edges, including at 125% and 175%.
pub(crate) const WIDTH: i32 = 243;
pub(crate) const ROW: i32 = 58;
pub(crate) const FOOT: i32 = 46;
pub(crate) const LATER_X: i32 = 156;
const EDGE: i32 = 1;
const RADIUS: i32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    Row(usize),
    Later,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    Account((usize, u32, u64)),
    Later,
}
pub struct Flyout {
    pub window: HWND,
    pub rows: Vec<usize>,
    pub offset: usize,
    pub cap: usize,
    pub hover: Option<Hit>,
    pub dpi: i32,
    anchor: RECT,
    work: RECT,
    down: Option<Press>,
    leave: u8,
}

impl Default for Flyout {
    fn default() -> Self {
        const EMPTY: RECT = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        Self {
            window: null_mut(),
            rows: vec![],
            offset: 0,
            cap: 0,
            hover: None,
            dpi: 96,
            anchor: EMPTY,
            work: EMPTY,
            down: None,
            leave: 0,
        }
    }
}

impl Flyout {
    fn px(&self, dip: i32) -> i32 {
        dip * self.dpi / 96
    }
    pub fn divider(&self) -> i32 {
        ROW * self.cap as i32
    }
    pub fn height(&self) -> i32 {
        self.divider() + FOOT + EDGE
    }
    pub fn size(&self) -> (i32, i32) {
        (self.px(WIDTH), self.px(self.height()))
    }
    fn place(&mut self) -> (i32, i32) {
        let r = self.work;
        let a = self.anchor;
        let above = a.top.min(r.bottom) - r.top;
        let below = r.bottom - a.bottom.max(r.top);
        let available = above.max(below) * 96 / self.dpi;
        let capacity = ((available - FOOT - EDGE) / ROW).clamp(1, 12);
        self.cap = self.rows.len().min(capacity as usize);
        self.offset = self.offset.min(self.rows.len() - self.cap);
        let (width, height) = self.size();
        let x = ((a.left + a.right - width) / 2)
            .min(r.right - width)
            .max(r.left);
        let y = if above >= height || above >= below {
            a.top - height
        } else {
            a.bottom
        };
        (x, y.min(r.bottom - height).max(r.top))
    }
    unsafe fn round(&self) {
        let (width, height) = self.size();
        let diameter = self.px(2 * RADIUS);
        let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter);
        if !region.is_null() && SetWindowRgn(self.window, region, 0) == 0 {
            DeleteObject(region);
        }
    }
    fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        if x < self.px(EDGE) || x >= self.px(WIDTH - EDGE) || y < self.px(EDGE) {
            return None;
        }
        if y < self.px(self.divider()) {
            return (0..self.cap)
                .find(|k| y < self.px(ROW * (*k as i32 + 1)))
                .map(|k| Hit::Row(self.offset + k));
        }
        (x >= self.px(LATER_X)
            && y >= self.px(self.divider() + 1)
            && y < self.px(self.height() - EDGE))
        .then_some(Hit::Later)
    }
    fn press(&self, hit: Option<Hit>, items: &[Hosted]) -> Option<Press> {
        match hit? {
            Hit::Later => Some(Press::Later),
            Hit::Row(k) => Some(Press::Account(items.get(*self.rows.get(k)?)?.c.identity())),
        }
    }
}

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
    pub(super) fn unread_list(&self, rows: &[usize]) -> String {
        let mut s = String::from(TITLE);
        for &i in rows {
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
        if GetCursorPos(&mut p) == 0 {
            return;
        }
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
        let mut anchor = zeroed();
        let id = shell_icons::Address::Window(self.h as usize, 1).icon();
        if Shell_NotifyIconGetRect(&id, &mut anchor) == 0
            && anchor.right > anchor.left
            && anchor.bottom > anchor.top
        {
            // Ignore a late callback after the pointer has left the icon.
            if PtInRect(&anchor, p) == 0 {
                return;
            }
        } else {
            let gap = 8 * d / 96;
            anchor = RECT {
                left: p.x - gap,
                top: p.y - gap,
                right: p.x + gap,
                bottom: p.y + gap,
            };
        }
        let mut fly = Flyout {
            rows,
            dpi: d,
            anchor,
            work: m.rcWork,
            ..Default::default()
        };
        let (x, y) = fly.place();
        let (width, height) = fly.size();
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
        fly.window = popup;
        fly.round();
        self.extra.fly = fly;
        self.paint_fly();
        ShowWindow(popup, SW_SHOWNOACTIVATE);
    }
    pub(super) unsafe fn refresh_tip(&mut self, rows: Vec<usize>) {
        if self.extra.fly.window.is_null() {
            return;
        }
        if rows.is_empty() {
            self.hide_tip();
            return;
        }
        let f = &mut self.extra.fly;
        let old_size = f.size();
        f.rows = rows;
        f.hover = None;
        let (x, y) = f.place();
        let (width, height) = f.size();
        if old_size != (width, height) {
            SetWindowPos(
                f.window,
                null_mut(),
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
            f.round();
        }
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
        if PtInRect(&rect, p) != 0 {
            f.leave = 0;
            return;
        }
        f.down = None;
        let repaint = f.hover.take().is_some();
        let mut anchor = f.anchor;
        InflateRect(&mut anchor, f.px(3), f.px(3));
        if PtInRect(&anchor, p) != 0 {
            f.leave = 0;
        } else {
            f.leave += 1;
            if f.leave >= 5 {
                self.hide_tip();
                return;
            }
        }
        if repaint {
            self.paint_fly();
        }
    }
    pub unsafe fn fly_click(&mut self, m: &MSG) -> bool {
        let f = &mut self.extra.fly;
        if f.window.is_null() || m.hwnd != f.window {
            return false;
        }
        let hit = f.hit(m.lParam as i16 as i32, (m.lParam >> 16) as i16 as i32);
        match m.message {
            WM_MOUSEWHEEL => {
                let prev = f.offset;
                if (m.wParam >> 16) as i16 > 0 {
                    f.offset = f.offset.saturating_sub(1)
                } else {
                    f.offset = (f.offset + 1).min(f.rows.len().saturating_sub(f.cap))
                }
                if prev != f.offset {
                    f.down = None;
                    let mut p = m.pt;
                    ScreenToClient(f.window, &mut p);
                    f.hover = f.hit(p.x, p.y);
                    self.paint_fly();
                }
                true
            }
            WM_MOUSEMOVE => {
                if hit != f.hover {
                    f.hover = hit;
                    self.paint_fly()
                }
                true
            }
            WM_LBUTTONDOWN => {
                f.down = f.press(hit, &self.items);
                true
            }
            WM_LBUTTONUP => {
                // Counts may reorder rows between button down and button up.
                let pressed = f.down.take();
                if pressed.is_some() && pressed == f.press(hit, &self.items) {
                    match hit {
                        Some(Hit::Later) => self.defer_unread(),
                        Some(Hit::Row(k)) => {
                            let i = f.rows[k];
                            self.hide_tip();
                            self.unread_target(i)
                        }
                        None => {}
                    }
                }
                true
            }
            _ => false,
        }
    }
    pub unsafe fn unread_target(&mut self, i: usize) {
        if !self
            .items
            .get(i)
            .is_some_and(|v| v.unread > 0 && v.watch.stale.is_none())
        {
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
