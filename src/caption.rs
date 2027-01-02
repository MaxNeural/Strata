//! A pure translation of a restored window must not negotiate a new
//! client area. Follow the latest screen point, not stale queued client
//! coordinates. Maximized drag and edge docking remain native.
use super::*;
use std::time::Instant;

#[derive(Clone, Copy)]
pub struct Travel {
    initial: POINT,
    origin: POINT,
    last: POINT,
    threshold: i32,
    moving: bool,
}
impl Travel {
    pub fn new(r: RECT, pointer: POINT, threshold: i32) -> Self {
        let origin = POINT {
            x: r.left,
            y: r.top,
        };
        Self {
            initial: pointer,
            origin,
            last: origin,
            threshold,
            moving: false,
        }
    }
    pub fn target(&self, point: POINT) -> Option<POINT> {
        let dx = point.x.saturating_sub(self.initial.x);
        let dy = point.y.saturating_sub(self.initial.y);
        if !self.moving && dx.saturating_abs().max(dy.saturating_abs()) < self.threshold {
            return None;
        }
        let p = POINT {
            x: self.origin.x.saturating_add(dx),
            y: self.origin.y.saturating_add(dy),
        };
        (p.x != self.last.x || p.y != self.last.y).then_some(p)
    }
    pub unsafe fn apply(&mut self, h: HWND, point: POINT) -> bool {
        let Some(p) = self.target(point) else {
            return true;
        };
        if SetWindowPos(
            h,
            null_mut(),
            p.x,
            p.y,
            0,
            0,
            SWP_NOSIZE
                | SWP_NOACTIVATE
                | SWP_NOZORDER
                | SWP_NOOWNERZORDER
                | SWP_NOSENDCHANGING
                | SWP_DEFERERASE,
        ) == 0
        {
            return false;
        }
        desktop::resize(h, |app| {
            if app.extra.motion.active {
                app.extra.motion.drop_point = Some(point);
            }
            // The cached origin belongs to the old monitor until the
            // pending resize has run. Anchoring to it here can trigger a
            // second cross-process move on each pointer sample.
            if app.extra.motion.changed || !GetPropW(h, placement::DPI_PENDING).is_null() {
                return;
            }
            if let Some(client) = app.items.get(app.selected) {
                client.anchor();
            }
        });
        self.moving = true;
        self.last = p;
        true
    }
}
pub fn header(x: i32, y: i32, side: i32, dpi: i32, title: chrome::Title) -> bool {
    let px = |v: i32| v * dpi / 96;
    let cx = sidebar::button(side);
    // The top four DIPs of this button overlap the caption.
    if x >= px(cx - 16) && x < px(cx + 16) && y >= px(28) && y < px(60) {
        return false;
    }
    y >= 0
        && x >= 0
        && if x < px(side) {
            y < px(70)
        } else {
            title.draggable(x - px(side), y)
        }
}

/// Coalesce pointer events to a single pending frame. The most recent
/// pointer is sampled at presentation time, never replayed from a queue.
pub const FRAME_TIMER: usize = 5;
pub struct Cadence {
    period: std::time::Duration,
    last: Option<Instant>,
}
impl Cadence {
    pub fn new(hz: i32) -> Self {
        let hz = if hz < 40 { 60 } else { hz.min(120) };
        Self {
            period: std::time::Duration::from_micros(1_000_000 / hz as u64),
            last: None,
        }
    }
    pub fn remaining(&self, now: Instant) -> u32 {
        let Some(last) = self.last else { return 0 };
        let wait = self
            .period
            .saturating_sub(now.saturating_duration_since(last));
        wait.as_micros().div_ceil(1000) as u32
    }
    pub fn sent(&mut self, now: Instant) {
        self.last = Some(now);
    }
}

#[derive(Clone, Copy)]
pub struct Border {
    edge: u32,
    base: RECT,
    initial: POINT,
    min: POINT,
    previous: RECT,
}
impl Border {
    pub fn new(edge: u32, base: RECT, initial: POINT, min: POINT) -> Self {
        Self {
            edge,
            base,
            initial,
            min,
            previous: base,
        }
    }
    pub fn target(&self, p: POINT) -> RECT {
        let mut r = self.base;
        let dx = p.x.saturating_sub(self.initial.x);
        let dy = p.y.saturating_sub(self.initial.y);
        match self.edge {
            HTLEFT | HTTOPLEFT | HTBOTTOMLEFT => {
                r.left = r.left.saturating_add(dx).min(r.right - self.min.x)
            }
            HTRIGHT | HTTOPRIGHT | HTBOTTOMRIGHT => {
                r.right = r.right.saturating_add(dx).max(r.left + self.min.x)
            }
            _ => {}
        }
        match self.edge {
            HTTOP | HTTOPLEFT | HTTOPRIGHT => {
                r.top = r.top.saturating_add(dy).min(r.bottom - self.min.y)
            }
            HTBOTTOM | HTBOTTOMLEFT | HTBOTTOMRIGHT => {
                r.bottom = r.bottom.saturating_add(dy).max(r.top + self.min.y)
            }
            _ => {}
        }
        r
    }
    pub unsafe fn apply(&mut self, h: HWND, p: POINT) -> bool {
        let r = self.target(p);
        let a = self.previous;
        if r.left == a.left && r.right == a.right && r.top == a.top && r.bottom == a.bottom {
            return true;
        }
        if SetWindowPos(
            h,
            null_mut(),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_DEFERERASE | SWP_NOSENDCHANGING,
        ) == 0
        {
            return false;
        }
        self.previous = r;
        true
    }
}

struct Session {
    travel: Travel,
    border: Option<Border>,
    bounds: RECT,
    edge: i32,
    redraw: bool,
    armed: bool,
    rate: Cadence,
}
#[derive(Default)]
pub struct Caption(Option<Session>);
pub enum Route {
    Normal,
    Handled,
    Native(LPARAM),
}
impl Caption {
    pub fn active(&self) -> bool {
        self.0.is_some()
    }
    /// Feed a known screen point to an already captured drag in a live test.
    /// Leave the user's physical cursor alone.
    #[cfg(all(test, feature = "live-check"))]
    pub(crate) unsafe fn sample_move(&mut self, h: HWND, p: POINT) -> bool {
        GetCapture() == h
            && self
                .0
                .as_mut()
                .is_some_and(|s| s.border.is_none() && s.travel.apply(h, p))
    }
    pub unsafe fn begin(&mut self, app: &mut App, msg: &MSG) -> bool {
        let h = app.h;
        let hit = msg.wParam as u32;
        if msg.hwnd != h
            || msg.message != WM_NCLBUTTONDOWN
            || !(hit == HTCAPTION || (HTLEFT..=HTBOTTOMRIGHT).contains(&hit))
            || app.page != 0
            || app.extra.drag.is_some()
            || IsZoomed(h) != 0
            || GetForegroundWindow() != h
            || !GetCapture().is_null()
        {
            return false;
        }
        let mut full: BOOL = 1;
        if SystemParametersInfoW(SPI_GETDRAGFULLWINDOWS, 0, &mut full as *mut _ as _, 0) != 0
            && full == 0
        {
            return false;
        }
        let mut r: RECT = zeroed();
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as _;
        let anchor = POINT {
            x: msg.lParam as i16 as i32,
            y: (msg.lParam >> 16) as i16 as i32,
        };
        if GetWindowRect(h, &mut r) == 0
            || GetMonitorInfoW(MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST), &mut mi) == 0
        {
            return false;
        }
        if hit == HTCAPTION && r.top == mi.rcWork.top && r.bottom == mi.rcWork.bottom {
            return false;
        }
        let border = if hit == HTCAPTION {
            None
        } else {
            let mut limits: MINMAXINFO = zeroed();
            placement::limit(h, &mut limits);
            let min = limits.ptMinTrackSize;
            if min.x <= 0 || min.y <= 0 {
                return false;
            }
            Some(Border::new(hit, r, anchor, min))
        };
        let dc = GetDC(h);
        let hz = if dc.is_null() {
            60
        } else {
            let v = GetDeviceCaps(dc, VREFRESH as _);
            ReleaseDC(h, dc);
            v
        };
        SetCapture(h);
        if GetCapture() != h {
            return false;
        }
        // With large drags the shell repeatedly uncovers slivers at the
        // monitor edge. Keep the same fast WM_PAINT surface for both paths.
        app.extra.motion.begin();
        let d = app.dpi();
        self.0 = Some(Session {
            travel: Travel::new(r, anchor, (2 * d / 96).max(2)),
            border,
            bounds: mi.rcMonitor,
            edge: (8 * d / 96).max(6),
            redraw: false,
            armed: false,
            rate: Cadence::new(hz),
        });
        true
    }
    unsafe fn finish(&mut self, h: HWND, canceled: bool) {
        let Some(mut s) = self.0.take() else { return };
        if s.armed {
            KillTimer(h, FRAME_TIMER);
        }
        if GetCapture() == h {
            ReleaseCapture();
        }
        if let Some(border) = &mut s.border {
            if canceled {
                border.apply(h, border.initial);
            }
        } else if canceled && s.travel.moving {
            s.travel.apply(h, s.travel.initial);
        }
        SendMessageW(h, WM_EXITSIZEMOVE, 0, 0);
        if s.redraw {
            PostMessageW(h, DRAW, 0, 0);
        }
    }
    // Called with App owned by desktop::during. WM_SIZE/WM_PAINT are free
    // to reenter the normal cached surface code during SetWindowPos.
    pub unsafe fn track(&mut self, h: HWND, msg: &MSG) -> Route {
        let Some(s) = self.0.as_mut() else {
            return Route::Normal;
        };
        if GetCapture() != h
            || GetForegroundWindow() != h
            || IsZoomed(h) != 0
            || IsIconic(h) != 0
            || matches!(
                msg.message,
                WM_CANCELMODE
                    | WM_CAPTURECHANGED
                    | WM_CLOSE
                    | WM_HOTKEY
                    | KEY_RELAY
                    | WM_SYSCOMMAND
                    | WM_DISPLAYCHANGE
                    | WM_SYSKEYDOWN
                    | WM_RBUTTONDOWN
                    | CLIENT_GONE
            )
            || msg.hwnd == h
                && msg.message == EVENT
                && matches!(msg.wParam as u32, WM_SIZE | WM_CLOSE | WM_ENDSESSION)
        {
            self.finish(h, false);
            return Route::Normal;
        }
        if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize {
            self.finish(h, true);
            return Route::Handled;
        }
        if msg.hwnd != h {
            return Route::Normal;
        }
        let timer = msg.message == WM_TIMER && msg.wParam == FRAME_TIMER;
        if timer || matches!(msg.message, WM_MOUSEMOVE | WM_LBUTTONUP | WM_NCLBUTTONUP) {
            if timer {
                KillTimer(h, FRAME_TIMER);
                if !s.armed {
                    return Route::Handled;
                }
                s.armed = false;
            }
            let released = matches!(msg.message, WM_LBUTTONUP | WM_NCLBUTTONUP);
            let now = Instant::now();
            let until = s.rate.remaining(now);
            if !released && until > 0 {
                if !s.armed {
                    s.armed = SetTimer(h, FRAME_TIMER, until.max(10), None) != 0;
                }
                if s.armed {
                    return Route::Handled;
                }
            }
            if s.armed {
                KillTimer(h, FRAME_TIMER);
                s.armed = false;
            }
            let mut p = msg.pt;
            if !released && GetCursorPos(&mut p) == 0 {
                p = msg.pt;
            }
            let near = p.x <= s.bounds.left + s.edge
                || p.x >= s.bounds.right - s.edge
                || p.y <= s.bounds.top + s.edge
                || p.y >= s.bounds.bottom - s.edge;
            if s.border.is_none() && near && !released && s.travel.target(p).is_some() {
                self.finish(h, false);
                return Route::Native((p.y as u16 as isize) << 16 | p.x as u16 as isize);
            }
            s.rate.sent(now);
            let ok = if let Some(border) = &mut s.border {
                border.apply(h, p)
            } else {
                s.travel.apply(h, p)
            };
            if !ok || released {
                self.finish(h, false);
            }
            return Route::Handled;
        }
        match msg.message {
            WM_MOUSELEAVE => {
                desktop::resize(h, |a| s.redraw |= a.hover.take().is_some());
                Route::Handled
            }
            WM_PAINT => {
                DispatchMessageW(msg);
                Route::Handled
            }
            WM_TIMER if msg.wParam == motion::RESIZE_TIMER => {
                DispatchMessageW(msg);
                Route::Handled
            }
            DRAW => {
                s.redraw = true;
                Route::Handled
            }
            DRAW_RAIL => {
                let mut defer = s.border.is_some();
                desktop::resize(h, |a| {
                    defer |= a.extra.filter || a.extra.focus.is_some();
                    if defer {
                        a.extra.rail_queued = false;
                        s.redraw = true;
                    }
                });
                if defer {
                    Route::Handled
                } else {
                    Route::Normal
                }
            }
            WM_TIMER if msg.wParam == 1 || msg.wParam == 2 => Route::Handled,
            _ => Route::Normal,
        }
    }
}

#[test]
fn header_leaves_controls_and_accounts_interactive() {
    for d in [96, 120, 144, 168, 192, 240] {
        let hit = |x, y, side| {
            header(
                x * d / 96,
                y * d / 96,
                side,
                d,
                chrome::Title::new(chrome::Profile::WeChat, (1160 - side) * d / 96, d, d, false),
            )
        };
        assert!(hit(32, 42, 216));
        assert!(hit(600, 18, 216));
        assert!(!hit(174, 44, 216));
        assert!(!hit(44, 44, 88));
        assert!(!hit(32, 78, 216));
        assert!(!hit(1136, 16, 216));
        assert!(!hit(440, 32, 216));
    }
}
#[test]
fn move_anchors_to_initial_point_on_any_monitor() {
    let rect = RECT {
        left: -1350,
        top: 180,
        right: -250,
        bottom: 920,
    };
    let p = POINT { x: -900, y: 190 };
    let mut drag = Travel::new(rect, p, 4);
    assert!(drag.target(POINT { x: -899, y: 191 }).is_none());
    let a = drag.target(POINT { x: -270, y: 215 }).unwrap();
    assert_eq!((a.x, a.y), (-720, 205));
    drag.last = a;
    drag.moving = true;
    assert!(drag.target(POINT { x: -270, y: 215 }).is_none());
    let back = drag.target(p).unwrap();
    assert_eq!((back.x, back.y), (rect.left, rect.top));
}

#[test]
fn translation_changes_position_without_changing_client_size() {
    unsafe {
        let h = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            windows_sys::core::w!("STATIC"),
            null(),
            WS_POPUP | WS_CLIPCHILDREN,
            -2740,
            118,
            1750,
            985,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!h.is_null());
        let mut rect: RECT = zeroed();
        assert_ne!(GetWindowRect(h, &mut rect), 0);
        let pointer = POINT {
            x: rect.left + 354,
            y: rect.top + 30,
        };
        let mut travel = Travel::new(rect, pointer, 3);
        let mut current: RECT = zeroed();
        for (dx, dy) in [(45, -20), (370, 170), (-200, 65), (-200, 65), (0, 0)] {
            assert!(travel.apply(
                h,
                POINT {
                    x: pointer.x + dx,
                    y: pointer.y + dy
                }
            ));
            assert_ne!(GetWindowRect(h, &mut current), 0);
            assert_eq!(
                [current.left, current.top, current.right, current.bottom],
                [
                    rect.left + dx,
                    rect.top + dy,
                    rect.right + dx,
                    rect.bottom + dy
                ]
            );
        }
        DestroyWindow(h);
    }
}

#[test]
fn border_anchors_and_minimum_work_for_all_edges() {
    let r = RECT {
        left: -1400,
        top: 50,
        right: -100,
        bottom: 950,
    };
    let p = POINT { x: 0, y: 0 };
    for e in HTLEFT..=HTBOTTOMRIGHT {
        let b = Border::new(e, r, p, POINT { x: 880, y: 640 });
        let left = matches!(e, HTLEFT | HTTOPLEFT | HTBOTTOMLEFT);
        let top = matches!(e, HTTOP | HTTOPLEFT | HTTOPRIGHT);
        let bottom = matches!(e, HTBOTTOM | HTBOTTOMLEFT | HTBOTTOMRIGHT);
        let right = matches!(e, HTRIGHT | HTTOPRIGHT | HTBOTTOMRIGHT);
        let a = b.target(POINT {
            x: if left { 1800 } else { -1800 },
            y: if top { 1400 } else { -1400 },
        });
        assert_eq!(a.right - a.left, if left || right { 880 } else { 1300 });
        assert_eq!(a.bottom - a.top, if top || bottom { 640 } else { 900 });
        if !left {
            assert_eq!(a.left, r.left)
        }
        if !right {
            assert_eq!(a.right, r.right)
        }
        if !top {
            assert_eq!(a.top, r.top)
        }
        if !bottom {
            assert_eq!(a.bottom, r.bottom)
        }
    }
}
#[test]
fn cursor_burst_has_no_backlog() {
    let origin = Instant::now();
    for (hz, frames) in [(0, 59), (60, 59), (120, 112), (1000, 112)] {
        let mut gate = Cadence::new(hz);
        let mut sent = 0;
        for ms in 0..1000 {
            let now = origin + std::time::Duration::from_millis(ms);
            if gate.remaining(now) == 0 {
                gate.sent(now);
                sent += 1;
            }
        }
        assert_eq!(sent, frames);
        assert_eq!(
            gate.remaining(origin + std::time::Duration::from_secs(5)),
            0
        );
    }
}
