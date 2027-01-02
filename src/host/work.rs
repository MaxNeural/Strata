//! Route WeCom's own title gestures to Strata. A cross-thread control cannot
//! reliably receive clicks through HTTRANSPARENT. Keep such pixels physically
//! outside the host-owned input window instead.
use super::*;
use std::{
    thread::{Builder, JoinHandle},
    time::{Duration, Instant},
};

mod map;
use map::Area;

const CLASS_NAME: *const u16 = windows_sys::core::w!("Strata.WeCom.Header.01");

unsafe extern "system" fn proc(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    match m {
        WM_NCHITTEST => HTCAPTION as _,
        // Down messages are routed in the application loop. Never start a
        // local drag on this child if a modal loop dispatched a late message.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => 0,
        WM_MOUSEACTIVATE => MA_ACTIVATE as _,
        _ => DefWindowProcW(h, m, a, b),
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
struct Geometry {
    origin: [i32; 2],
    width: i32,
    dpi: i32,
}
impl Geometry {
    unsafe fn aligned(frame: HWND, client: HWND, main: HWND) -> Option<Self> {
        let (mut f, mut c): (RECT, RECT) = (zeroed(), zeroed());
        if GetWindowRect(frame, &mut f) == 0
            || GetWindowRect(client, &mut c) == 0
            || f.left != c.left
            || f.top != c.top
            || (f.right - c.right).abs() > 1
            || IsWindowVisible(client) == 0
            || IsWindowEnabled(client) == 0
        {
            return None;
        }
        Some(Self {
            origin: [f.left, f.top],
            width: f.right - f.left,
            dpi: (GetDpiForWindow(main) as i32).max(placement::layout_scale(main)),
        })
    }

    // The worker owns no windows and never blocks the UI thread. A timeout,
    // move or stale client discards the whole answer, never a partial region.
    unsafe fn measure(
        self,
        client: HWND,
        owner: u32,
        frame: HWND,
        previous: Option<Vec<Area>>,
    ) -> Option<Vec<Area>> {
        let started = Instant::now();
        let mut calls = 0;
        let valid =
            || pid(client) == owner && GetParent(client) == frame && IsWindowVisible(client) != 0;
        let mut hit = |x: i32, y: i32| {
            calls += 1;
            if started.elapsed() > Duration::from_millis(320) || calls > 4096 || !valid() {
                return None;
            }
            let x = i16::try_from(self.origin[0] + x).ok()?;
            let y = i16::try_from(self.origin[1] + y).ok()?;
            let lp = ((y as u16 as isize) << 16) | x as u16 as isize;
            let mut code = 0;
            if SendMessageTimeoutW(
                client,
                WM_NCHITTEST,
                0,
                lp,
                SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT | SMTO_BLOCK,
                28,
                &mut code,
            ) == 0
            {
                return None;
            }
            Some(matches!(
                code as u32,
                HTCAPTION | HTTOP | HTLEFT | HTRIGHT | HTTOPLEFT | HTTOPRIGHT
            ))
        };
        if let Some(old) = previous {
            if map::matches(&old, self.width, self.dpi, &mut hit)? {
                #[cfg(all(test, feature = "live-check"))]
                println!(
                    "wecom_unchanged calls={calls} elapsed_ms={}",
                    started.elapsed().as_millis()
                );
                return Some(old);
            }
        }
        let result = map::measure(self.width, self.dpi, hit)?;
        #[cfg(all(test, feature = "live-check"))]
        println!(
            "wecom_shape calls={calls} rectangles={} elapsed_ms={}",
            result.len(),
            started.elapsed().as_millis()
        );
        Some(result)
    }
}

type Survey = JoinHandle<Option<(Geometry, Vec<Area>)>>;

#[derive(Default)]
pub(super) struct Header {
    pane: HWND,
    job: Option<Survey>,
    pending: Option<Instant>,
    visible: bool,
    areas: Vec<Area>,
    measured: Option<(i32, i32)>,
}

impl Header {
    pub(super) unsafe fn close(&mut self) {
        if !self.pane.is_null() {
            DestroyWindow(self.pane);
            self.pane = null_mut();
        }
    }

    pub(super) fn insert_after(&self) -> HWND {
        // HWND_TOP when no header is installed.
        self.pane
    }

    pub(super) unsafe fn invalidate(&mut self) {
        self.pending = Some(Instant::now());
        if self.visible {
            ShowWindow(self.pane, SW_HIDE);
            self.visible = false;
        }
    }

    pub(super) fn refresh(&mut self) {
        if self.pending.is_none() {
            self.pending = Some(Instant::now() + Duration::from_millis(90));
        }
    }

    pub(super) unsafe fn prime(&mut self, frame: HWND, main: HWND, width: i32) {
        let dpi = GetDpiForWindow(main).max(96) as i32;
        let areas = if self.measured == Some((width, dpi)) && !self.areas.is_empty() {
            self.areas.clone()
        } else {
            self.measured = None;
            map::initial(width, dpi)
        };
        self.set(frame, main, areas);
    }

    pub(super) unsafe fn service(&mut self, frame: HWND, c: &Candidate, main: HWND) {
        if self.visible && GetWindow(frame, GW_CHILD) == c.h {
            SetWindowPos(
                self.pane,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING,
            );
        }
        if let Some(job) = &self.job {
            if !job.is_finished() {
                return;
            }
            let result = self.job.take().unwrap().join().ok().flatten();
            if self.pending.is_none() {
                if let Some((at, areas)) = result {
                    if Geometry::aligned(frame, c.h, main) == Some(at)
                        && self.set(frame, main, areas)
                    {
                        self.measured = Some((at.width, at.dpi));
                        return;
                    }
                }
                self.pending = Some(Instant::now() + Duration::from_millis(350));
            }
        }
        if self.pending.is_none_or(|at| Instant::now() < at) {
            return;
        }
        let Some(at) = Geometry::aligned(frame, c.h, main) else {
            return;
        };
        // A live resize finishes on a worker and can skip place_frame's
        // non-live path when the last pointer position already matched.
        if !self.visible && self.measured != Some((at.width, at.dpi)) {
            self.prime(frame, main, at.width);
        }
        if IsHungAppWindow(c.h) != 0 {
            return;
        }
        let (client, owner, _) = c.identity();
        let frame = frame as usize;
        let previous = (self.measured == Some((at.width, at.dpi))).then(|| self.areas.clone());
        self.pending = None;
        self.job = Builder::new()
            .name("Strata title".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                at.measure(client as HWND, owner, frame as HWND, previous)
                    .map(|areas| (at, areas))
            })
            .ok();
        if self.job.is_none() {
            self.pending = Some(Instant::now() + Duration::from_secs(2));
        }
    }
    unsafe fn set(&mut self, frame: HWND, main: HWND, areas: Vec<Area>) -> bool {
        if areas.is_empty() {
            if self.visible {
                ShowWindow(self.pane, SW_HIDE);
            }
            self.visible = false;
            self.areas.clear();
            return true;
        }
        if self.visible && self.areas == areas {
            return true;
        }
        let old = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(frame));
        let ok = self.position(frame, main, &areas);
        if !old.is_null() {
            SetThreadDpiAwarenessContext(old);
        }
        if ok {
            self.areas = areas;
            self.visible = true;
        }
        ok
    }
    unsafe fn position(&mut self, frame: HWND, main: HWND, areas: &[Area]) -> bool {
        let mut rc: RECT = zeroed();
        if GetClientRect(frame, &mut rc) == 0 || rc.right < 1 {
            return false;
        }
        if self.pane.is_null() {
            let module = GetModuleHandleW(null());
            static READY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if !READY.get_or_init(|| {
                let class = WNDCLASSW {
                    style: CS_DBLCLKS,
                    lpfnWndProc: Some(proc),
                    hInstance: module,
                    hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                    hbrBackground: GetStockObject(GRAY_BRUSH) as _,
                    lpszClassName: CLASS_NAME,
                    ..zeroed()
                };
                RegisterClassW(&class) != 0
            }) {
                return false;
            }
            let pane = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_NOPARENTNOTIFY,
                CLASS_NAME,
                null(),
                WS_CHILD | WS_CLIPSIBLINGS,
                0,
                0,
                1,
                1,
                frame,
                null_mut(),
                module,
                null(),
            );
            if pane.is_null() {
                return false;
            }
            // Zero alpha would also discard hit testing. One alpha step of
            // neutral gray keeps the original toolbar visible without copying it.
            if SetLayeredWindowAttributes(pane, 0, 1, LWA_ALPHA) == 0 {
                DestroyWindow(pane);
                return false;
            }
            self.pane = pane;
        }
        let host = GetDpiForWindow(main).max(1) as i32;
        let local = GetDpiForWindow(frame).max(1) as i32;
        let scale = |v: i32| (v * local + host / 2) / host;
        let rgn = CreateRectRgn(0, 0, 0, 0);
        if rgn.is_null() {
            return false;
        }
        let mut height = 0;
        for &[l, t, r, b] in areas {
            let span = CreateRectRgn(scale(l), scale(t), scale(r), scale(b));
            if span.is_null() {
                DeleteObject(rgn);
                return false;
            }
            let result = CombineRgn(rgn, rgn, span, RGN_OR);
            DeleteObject(span);
            if result == RGN_ERROR {
                DeleteObject(rgn);
                return false;
            }
            height = height.max(scale(b));
        }
        if SetWindowRgn(self.pane, rgn, 1) == 0 {
            DeleteObject(rgn);
            return false;
        }
        SetWindowPos(
            self.pane,
            HWND_TOP,
            0,
            0,
            rc.right,
            height.min(rc.bottom),
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING,
        ) != 0
    }
}
impl Hosted {
    #[cfg(all(test, feature = "live-check"))]
    pub(crate) fn work_measured(&self) -> bool {
        self.work_header.measured.is_some()
            && self.work_header.pending.is_none()
            && self.work_header.job.is_none()
    }
    #[cfg(all(test, feature = "live-check"))]
    pub(crate) fn work_repaint_pending(&self) -> bool {
        self.work_repaint
    }
    pub(crate) fn is_work_header(&self, h: HWND) -> bool {
        self.shown && !h.is_null() && self.work_header.visible && self.work_header.pane == h
    }
}
impl App {
    pub(crate) fn refresh_work_title(&mut self) {
        if let Some(item) = self.items.get_mut(self.selected) {
            if item.shown && item.chrome.profile == chrome::Profile::WeCom {
                item.work_header.refresh();
            }
        }
    }
    pub(crate) fn route_header(&self, msg: &mut MSG) {
        if self.page == 0
            && matches!(
                msg.message,
                WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK | WM_NCLBUTTONUP
            )
            && msg.wParam == HTCAPTION as usize
            && self
                .items
                .get(self.selected)
                .is_some_and(|v| v.is_work_header(msg.hwnd))
        {
            // Non-client coordinates already use the screen coordinate space.
            msg.hwnd = self.h;
        }
    }
}
