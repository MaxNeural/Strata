use super::*;
mod resize;
mod wechat;
mod work;

// These IDs are also the namespace of persistent account keys. Values 1 and
// 2 are retired permanently. Never enumerate the backing table as a picker.
pub const PLATFORMS: [usize; 3] = [0, 4, 3];
pub fn supported(k: usize) -> bool {
    PLATFORMS.contains(&k)
}
pub fn excluded(exe: &str) -> bool {
    [
        "qq.exe",
        "qqnt.exe",
        "tim.exe",
        "feishu.exe",
        "lark.exe",
        "feishuapp.exe",
        "larkapp.exe",
        "qqsclauncher.exe",
        "qqex.exe",
        "strata.exe",
        "focuswindow.exe",
    ]
    .iter()
    .any(|name| name.eq_ignore_ascii_case(exe))
}
pub fn platform_for(exe: &str) -> Option<usize> {
    PLATFORMS
        .into_iter()
        .find(|&k| APPS[k].1.split(';').any(|e| e.eq_ignore_ascii_case(exe)))
}
pub const APPS: [(&str, &str, u32); 5] = [
    ("微信", "weixin.exe;wechat.exe", 0x12ac68),
    ("", "", 0),
    ("", "", 0),
    (
        "钉钉",
        "dingding.exe;dingtalk.exe;dingtalklauncher.exe",
        0x168bee,
    ),
    ("企业微信", "wxwork.exe", 0x2872d9),
];
#[derive(Clone)]
pub struct Candidate {
    pub h: HWND,
    pub pid: u32,
    pub start: u64,
    pub name: String,
    pub kind: usize,
    pub exe: String,
}
pub unsafe fn pid(h: HWND) -> u32 {
    let mut p = 0;
    GetWindowThreadProcessId(h, &mut p);
    p
}
// Re-use these checks immediately before attach. A window can go back to the
// tray, change owners or switch desktops after the picker was painted.
unsafe fn standalone(h: HWND) -> bool {
    if IsWindowVisible(h) == 0
        || !GetParent(h).is_null()
        || !GetWindow(h, GW_OWNER).is_null()
        || GetWindowLongW(h, GWL_STYLE) as u32 & WS_CHILD != 0
        || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
    {
        return false;
    }
    let mut hidden = 0u32;
    DwmGetWindowAttribute(h, DWMWA_CLOAKED as _, &mut hidden as *mut _ as _, 4);
    hidden == 0
}
unsafe extern "system" fn visit(h: HWND, data: LPARAM) -> BOOL {
    let (list, all) = &mut *(data as *mut (Vec<Candidate>, bool));
    let id = pid(h);
    if id == 0 || id == GetCurrentProcessId() || !standalone(h) {
        return 1;
    }
    let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
    if proc.is_null() {
        return 1;
    }
    let mut path = [0u16; 1024];
    let mut len = 1024;
    let ok = QueryFullProcessImageNameW(proc, 0, path.as_mut_ptr(), &mut len);
    let start = detect::start_time(proc);
    CloseHandle(proc);
    let Some(start) = start else { return 1 };
    if ok == 0 {
        return 1;
    }
    let path = String::from_utf16_lossy(&path[..len as usize]);
    let exe = path.rsplit('\\').next().unwrap_or("");
    if excluded(exe) {
        return 1;
    }
    let kind = platform_for(exe).unwrap_or(5);
    if kind == 5
        && (!*all
            || [
                "explorer.exe",
                "shellexperiencehost.exe",
                "applicationframehost.exe",
                "searchhost.exe",
                "systemsettings.exe",
                "taskmgr.exe",
            ]
            .iter()
            .any(|e| exe.eq_ignore_ascii_case(e)))
    {
        return 1;
    }
    let mut buf = [0u16; 256];
    let len = GetWindowTextW(h, buf.as_mut_ptr(), 256);
    if len == 0 && kind == 5 {
        return 1;
    }
    if kind < 5
        && !detect::primary(
            kind,
            &detect::class(h),
            &String::from_utf16_lossy(&buf[..len.max(0) as usize]),
            detect::normal_size(h),
        )
    {
        return 1;
    }
    let name = if len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        APPS[kind].0.into()
    };
    list.push(Candidate {
        h,
        pid: id,
        start,
        name,
        kind,
        exe: exe.into(),
    });
    1
}
pub unsafe fn recheck(t: &restart::Window) -> Option<Candidate> {
    let h = t.handle as HWND;
    if h.is_null()
        || pid(h) != t.pid
        || detect::process_time(t.pid) != Some(t.start)
        || !GetParent(h).is_null()
    {
        return None;
    }
    let mut matches = (Vec::<Candidate>::new(), t.kind == 5);
    visit(h, &mut matches as *mut _ as _);
    matches.0.pop().filter(|item| t.matches(item))
}
pub unsafe fn scan(all: bool) -> Vec<Candidate> {
    let mut v = (Vec::<Candidate>::new(), all);
    EnumWindows(Some(visit), &mut v as *mut _ as _);
    v.0.sort_by_key(|x| x.kind);
    v.0
}
// WeCom can suspend an entirely off-screen counter. Weixin can start
// painting at the main window's scale even though the far-left parking
// window has already switched to the left monitor's DPI. Keep ONLY the navigation
// corner inside a monitor, under a disabled, fully transparent parent.
// Never move an unverified (or partially transparent) surface on-screen.
const PARK_FLAGS: u32 = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT;
pub(crate) unsafe fn invisible_park(park: HWND) -> bool {
    let mut alpha = 255;
    let mut flags = 0;
    !park.is_null()
        && pid(park) == GetCurrentProcessId()
        && GetWindowLongW(park, GWL_EXSTYLE) as u32 & PARK_FLAGS == PARK_FLAGS
        && GetWindowLongW(park, GWL_STYLE) as u32 & WS_DISABLED != 0
        && GetLayeredWindowAttributes(park, null_mut(), &mut alpha, &mut flags) != 0
        && flags & LWA_ALPHA != 0
        && alpha == 0
}

unsafe fn work_anchor(
    main: HWND,
    child: HWND,
    width: i32,
    height: i32,
) -> Option<(i32, i32, i32, i32)> {
    let mut mon: MONITORINFO = zeroed();
    mon.cbSize = size_of::<MONITORINFO>() as _;
    if GetMonitorInfoW(MonitorFromWindow(main, MONITOR_DEFAULTTONEAREST), &mut mon) == 0 {
        return None;
    }
    let area = mon.rcWork;
    // A system-aware client can retain its original DPI on a different
    // screen. The full sampled area must remain inside the parent clip.
    let d = GetDpiForWindow(main)
        .max(GetDpiForWindow(child))
        .clamp(96, 480) as i32;
    let w = width.min((168 * d + 95) / 96);
    let h = height.min((216 * d + 95) / 96);
    if area.right - area.left < w || area.bottom - area.top < h {
        return None;
    }
    Some((
        area.left + (area.right - area.left - w) / 2,
        area.top + (area.bottom - area.top - h) / 2,
        w,
        h,
    ))
}

#[cfg(all(test, feature = "live-check"))]
thread_local! {
    pub(crate) static RESIZE_COST: std::cell::RefCell<Vec<[u128;4]>> = const { std::cell::RefCell::new(Vec::new()) };
}
pub struct Hosted {
    pub c: Candidate,
    pub frame: HWND,
    main: HWND,
    park: HWND,
    style: u32,
    ex: u32,
    place: WINDOWPLACEMENT,
    ding_rect: Option<RECT>,
    focus: HWND,
    focus_checks: std::cell::Cell<u8>,
    activated: std::cell::Cell<bool>,
    pub unread: u32,
    pub chrome: chrome::Cache,
    wechat_mask: Option<wechat::Mask>,
    work_header: work::Header,
    work_repaint: bool,
    clip_layout: Option<(chrome::Title, i32)>,
    last_size: (i32, i32, u32),
    last_origin: (i32, i32),
    last_fit: Option<std::time::Instant>,
    reflow: Option<resize::Reflow>,
    shown: bool,
    ghosts: Vec<(HWND, String, HWND)>,
    listener: companion::Listener,
    pub watch: accounts::Watch,
    pub avatar: Vec<u32>,
}
unsafe fn style(h: HWND, key: i32, value: u32) -> bool {
    // A style transition can already have cleared the extended bits
    // (notably WS_EX_WINDOWEDGE). Skip a second WM_STYLECHANGING in that case.
    let matches = || {
        SetLastError(0);
        let bits = GetWindowLongW(h, key) as u32;
        bits == value && (bits != 0 || (GetLastError() == 0 && IsWindow(h) != 0))
    };
    if matches() {
        #[cfg(all(test, feature = "live-check"))]
        if key == GWL_EXSTYLE && value == 0 && std::env::var_os("STRATA_TEST_STYLES").is_some() {
            println!("style_skip=already_zero");
        }
        return true;
    }
    SetLastError(0);
    if SetWindowLongW(h, key, value as i32) != 0 {
        return true;
    }
    let error = GetLastError();
    // A successful write from zero also returns zero. A window procedure
    // may have set last-error during a synchronous style notification.
    // Only accept an ambiguous failure if the exact bits were committed.
    if error == 0 || matches() {
        return true;
    }
    SetLastError(error);
    false
}
#[test]
fn unchanged_extended_style_does_not_notify_the_client() {
    // Setting the basic style can implicitly remove WS_EX_WINDOWEDGE.
    // A redundant write can then return an old style of zero and run native
    // client handlers which change the calling thread's last error.
    unsafe extern "system" fn watch(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
        let result = DefWindowProcW(h, m, a, b);
        if m == WM_STYLECHANGING && a as i32 == GWL_EXSTYLE {
            SetWindowLongPtrW(h, GWLP_USERDATA, 1);
            SetLastError(2);
        }
        result
    }
    unsafe {
        let name = w("Strata.StyleProbe");
        let module = GetModuleHandleW(null());
        let cls = WNDCLASSW {
            lpfnWndProc: Some(watch),
            hInstance: module,
            lpszClassName: name.as_ptr(),
            ..zeroed()
        };
        assert_ne!(RegisterClassW(&cls), 0);
        let h = CreateWindowExW(
            0,
            name.as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            120,
            120,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        assert!(!h.is_null());
        assert_eq!(GetWindowLongW(h, GWL_EXSTYLE), 0);
        SetWindowLongPtrW(h, GWLP_USERDATA, 0);
        let success = style(h, GWL_EXSTYLE, 0);
        let notified = GetWindowLongPtrW(h, GWLP_USERDATA) != 0;
        let changed = style(h, GWL_EXSTYLE, WS_EX_TOOLWINDOW);
        let actual = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        let reset = style(h, GWL_EXSTYLE, 0);
        DestroyWindow(h);
        UnregisterClassW(name.as_ptr(), module);
        assert!(!style(h, GWL_EXSTYLE, 0));
        println!(
            "zero_success={success} redundant_notify={notified} changed={changed} reset={reset}"
        );
        assert!(success && !notified && changed && reset);
        assert_eq!(actual & WS_EX_TOOLWINDOW, WS_EX_TOOLWINDOW);
    }
}

// DingTalk 7 can rescale an oversized normal placement a second time
// after reparenting. Use the actual screen rect for a normal window. If
// BOTH dimensions exceed the entire virtual desktop, use the last fitted
// client size within the work area. Leave valid multi-monitor spans alone.
fn ding_bounds(r: RECT, desktop: (i32, i32), work: RECT, fitted: (i32, i32, u32)) -> [i32; 4] {
    let width = r.right.saturating_sub(r.left).max(1);
    let height = r.bottom.saturating_sub(r.top).max(1);
    if width <= desktop.0 || height <= desktop.1 || desktop.0 <= 0 || desktop.1 <= 0 {
        return [r.left, r.top, width, height];
    }
    let fit = |n, extent: i32| if n > 0 { extent.min(n) } else { extent };
    let w = fit(fitted.0, (work.right - work.left).max(1));
    let h = fit(fitted.1, (work.bottom - work.top).max(1));
    [
        r.left.clamp(work.left, work.right - w),
        r.top.clamp(work.top, work.bottom - h),
        w,
        h,
    ]
}
impl Hosted {
    pub unsafe fn attach(parent: HWND, c: Candidate) -> Result<Self, String> {
        let h = c.h;
        if (!supported(c.kind) && c.kind != 5) || excluded(&c.exe) {
            return Err("此应用不支持接入".into());
        }
        if !c.valid()
            || detect::process_time(c.pid) != Some(c.start)
            || !standalone(h)
            || IsHungAppWindow(h) != 0
        {
            return Err("窗口已改变或无响应，请刷新列表".into());
        }
        if c.kind < APPS.len() && launch::supports(c.kind, std::path::Path::new(&c.exe)) {
            let mut title = [0u16; 256];
            let n = GetWindowTextW(h, title.as_mut_ptr(), title.len() as i32);
            if !detect::primary(
                c.kind,
                &detect::class(h),
                &String::from_utf16_lossy(&title[..n.max(0) as usize]),
                detect::normal_size(h),
            ) {
                return Err("主窗口状态已改变，请登录后重新选择".into());
            }
        }
        if elevation::requires_admin(&c) {
            return Err("客户端权限更高，请在添加账号中手动接入".into());
        }
        let mut affinity = 0;
        if GetWindowDisplayAffinity(h, &mut affinity) != 0 && affinity != 0 {
            return Err("此窗口启用了系统屏幕保护，无法接入。请检查客户端隐私设置".into());
        }
        let mut place: WINDOWPLACEMENT = zeroed();
        place.length = size_of::<WINDOWPLACEMENT>() as _;
        if GetWindowPlacement(h, &mut place) == 0 {
            return Err(format!("读取窗口位置失败（{}）", GetLastError()));
        }
        let mut screen = zeroed();
        let ding_rect = (c.kind == 3
            && place.showCmd == SW_SHOWNORMAL as u32
            && GetWindowRect(h, &mut screen) != 0
            && screen.right > screen.left
            && screen.bottom > screen.top)
            .then_some(screen);
        let old = GetWindowLongW(h, GWL_STYLE) as u32;
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        let ctx = GetWindowDpiAwarenessContext(h);
        let prev = SetThreadDpiAwarenessContext(ctx);
        let frame = CreateWindowExW(
            0,
            w("STATIC").as_ptr(),
            null(),
            WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            1,
            1,
            parent,
            null_mut(),
            null_mut(),
            null(),
        );
        if !prev.is_null() {
            SetThreadDpiAwarenessContext(prev);
        }
        if frame.is_null() {
            return Err("无法建立宿主窗口".into());
        }
        if !ctx.is_null()
            && AreDpiAwarenessContextsEqual(ctx, GetWindowDpiAwarenessContext(frame)) == 0
        {
            DestroyWindow(frame);
            return Err("客户端与容器的 DPI 模式不兼容，窗口已保持独立".into());
        }
        windows_sys::Win32::UI::Input::Ime::ImmAssociateContext(frame, null_mut());
        let profile = chrome::Profile::for_client(&c);
        let mut host = Self {
            c,
            frame,
            main: parent,
            park: null_mut(),
            style: old,
            ex,
            place,
            ding_rect,
            focus: null_mut(),
            focus_checks: Default::default(),
            activated: Default::default(),
            unread: 0,
            chrome: chrome::Cache::new(profile),
            wechat_mask: None,
            work_header: Default::default(),
            work_repaint: false,
            clip_layout: None,
            last_size: (0, 0, 0),
            last_origin: (0, 0),
            last_fit: None,
            reflow: None,
            shown: false,
            ghosts: vec![],
            listener: Default::default(),
            watch: Default::default(),
            avatar: vec![],
        };
        host.remember_focus();
        if IsIconic(h) != 0 || IsZoomed(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        // Let the shell remove the old task button while it still belongs to
        // the original top-level window. Restore uses the inverse sequence.
        ShowWindow(h, SW_HIDE);
        let mut stage = "设置窗口样式";
        let stripped = old
            & !(WS_POPUP
                | WS_VISIBLE
                | WS_MINIMIZE
                | WS_MAXIMIZE
                | WS_CAPTION
                | WS_SYSMENU
                | WS_THICKFRAME
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX);
        let mut ok = style(
            h,
            GWL_STYLE,
            stripped | WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS,
        ) && style(
            h,
            GWL_EXSTYLE,
            ex & !(WS_EX_APPWINDOW
                | WS_EX_NOACTIVATE
                | WS_EX_WINDOWEDGE
                | WS_EX_CLIENTEDGE
                | WS_EX_DLGMODALFRAME
                | WS_EX_STATICEDGE),
        );
        if ok {
            stage = "绑定父窗口";
            SetLastError(0);
            SetParent(h, frame);
            ok = GetParent(h) == frame;
        }
        if !ok {
            let err = GetLastError();
            host.restore();
            return Err(format!("{stage}失败（{err}），请确认权限与兼容性"));
        }
        ShowWindow(h, SW_SHOWNOACTIVATE);
        host.listener = companion::Listener::attach(parent, &host.c);
        if matches!(host.c.kind, 3 | 4) {
            host.suppress_ghosts();
        }
        Ok(host)
    }
    unsafe fn parking_window(&mut self, width: i32, height: i32) -> HWND {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN).saturating_sub(width + 256);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        if self.park.is_null() {
            let old = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(self.frame));
            // A regular fully off-screen window has a NULLREGION clip. A
            // layered parent keeps a redirected surface for its children,
            // even off-screen. No need to ask a parked client to repaint.
            self.park = CreateWindowExW(
                PARK_FLAGS,
                w("STATIC").as_ptr(),
                null(),
                WS_POPUP | WS_CLIPCHILDREN | WS_DISABLED,
                x,
                y,
                width,
                height,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if !self.park.is_null() && SetLayeredWindowAttributes(self.park, 0, 0, LWA_ALPHA) == 0 {
                // Preserve window switching if redirection is unavailable.
                // The reader rejects an empty clip and can use the tray hint.
                SetWindowLongW(
                    self.park,
                    GWL_EXSTYLE,
                    (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as _,
                );
            }
            if !old.is_null() {
                SetThreadDpiAwarenessContext(old);
            }
        }
        if !self.park.is_null() {
            let (x, y, w, h) = if matches!(self.c.kind, 0 | 4) && invisible_park(self.park) {
                work_anchor(self.main, self.c.h, width, height).unwrap_or((x, y, width, height))
            } else {
                (x, y, width, height)
            };
            if SetWindowPos(
                self.park,
                HWND_BOTTOM,
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
            ) == 0
            {
                return null_mut();
            }
        }
        self.park
    }
    /// Measured client insets in host pixels, ordered left/top/right/bottom.
    /// Excludes Strata's title and resize grips. No client query during paint.
    pub(crate) fn wechat_insets(&self) -> [i32; 4] {
        self.wechat_mask.map_or([0; 4], |mask| mask.insets)
    }
    unsafe fn clip_matches(&self, w: i32, h: i32, dpi: u32) -> bool {
        self.c.kind >= 5
            || self.clip_layout
                == Some((
                    chrome::Title::window(self.main, self.chrome.profile, w, dpi as i32),
                    h,
                ))
    }
    unsafe fn clip(
        &mut self,
        on: bool,
        w: i32,
        h: i32,
        dpi: u32,
        measured: Option<[i32; 4]>,
    ) -> bool {
        if !on || self.c.kind >= 5 {
            self.wechat_mask = None;
            self.clip_layout = None;
            SetWindowRgn(self.frame, null_mut(), 0);
            return false;
        }
        // SetWindowRgn consumes frame-local pixels. Windows scales the
        // region of a system-aware child again when compositing it on a
        // different monitor. Scale the mask only, never its HWND bounds.
        let host = GetDpiForWindow(self.main).max(1) as i32;
        let native = GetDpiForWindow(self.frame).max(1) as i32;
        let px = |v: i32| ((v * native + host / 2) / host).max(0);
        let d = dpi.max(64) as i32;
        let r = px(14 * d / 96);
        let zoomed = IsZoomed(self.main) != 0;
        let crop = if self.c.kind == 0 {
            let next = wechat::Layout {
                frame: [self.last_size.0, self.last_size.1],
                viewport: [w, h],
                scale: [d, host, native],
                zoomed,
            }
            .resolve(self.wechat_mask, measured);
            if self.wechat_mask == Some(next) {
                return false;
            }
            Some(next)
        } else {
            None
        };
        // The client covers the full host frame. A hit on its HWND cannot
        // reach Strata's WM_NCHITTEST. Expose a slim, curved resize grip
        // without changing the actual layout or size of the chat window.
        let title = chrome::Title::new(self.chrome.profile, w, d, host, zoomed);
        let grip = title.grip();
        let mask = CreateRoundRectRgn(
            0,
            0,
            px(w - grip).max(1) + 1,
            px(h - grip).max(1) + 1,
            2 * r,
            2 * r,
        );
        if mask.is_null() {
            return false;
        }
        // Intersect with the actual client area, preserving the existing
        // rounded grip and title cutouts. Only our frame gets a region.
        if let Some(crop) = crop {
            if !crop.intersect(mask) {
                DeleteObject(mask);
                return false;
            }
        }
        // Only the pixels removed here can reach the parent hit test.
        for [left, top, right, bottom] in title.holes() {
            if left >= right || top >= bottom {
                continue;
            }
            let rect = CreateRectRgn(px(left), px(top), px(right), px(bottom));
            if rect.is_null() {
                DeleteObject(mask);
                return false;
            }
            let result = CombineRgn(mask, mask, rect, RGN_DIFF);
            DeleteObject(rect);
            if result == RGN_ERROR {
                // Do not cache an incomplete title region.
                DeleteObject(mask);
                return false;
            }
        }
        if SetWindowRgn(self.frame, mask, 0) == 0 {
            DeleteObject(mask);
            return false;
        }
        self.wechat_mask = crop;
        self.clip_layout = Some((title, h));
        true
    }
    pub unsafe fn layout(&mut self, r: RECT, selected: bool) {
        self.place_frame(r, selected, false);
    }
    pub(super) fn resizing(&self) -> bool {
        self.reflow.is_some()
    }
    unsafe fn finish_resize(&mut self) -> bool {
        if let Some(work) = &mut self.reflow {
            if !work.finish() {
                return false;
            }
            self.reflow = None;
            self.last_fit = None;
            self.chrome.retry();
        }
        true
    }
    pub(super) unsafe fn live_size(&mut self, r: RECT) {
        if let Some(work) = &self.reflow {
            if work.draining() && !work.finished() {
                // A second gesture began before the first one settled.
                // Its next tick or release will consume the newest bounds.
                return;
            }
            if work.finished() {
                self.finish_resize();
            }
        }
        self.place_frame(r, true, true);
    }
    pub(super) unsafe fn release_size(&mut self, r: RECT) {
        if self.reflow.as_ref().is_some_and(|work| !work.draining()) {
            self.live_size(r);
            if let Some(work) = &mut self.reflow {
                work.drain();
            }
        } else {
            self.layout(r, true);
        }
    }
    // Verify the physical frame, not only the cached request or the
    // client-to-frame offset. Both HWNDs can be aligned at the old DPI.
    unsafe fn frame_matches(&self, r: RECT) -> bool {
        let mut origin = POINT {
            x: r.left,
            y: r.top,
        };
        let mut actual: RECT = zeroed();
        GetParent(self.frame) == self.main
            && ClientToScreen(self.main, &mut origin) != 0
            && GetWindowRect(self.frame, &mut actual) != 0
            && actual.left == origin.x
            && actual.top == origin.y
            && actual.right - actual.left == r.right - r.left
            && actual.bottom - actual.top == r.bottom - r.top
    }
    unsafe fn place_frame(&mut self, r: RECT, selected: bool, resizing: bool) {
        let final_fit = !resizing && self.reflow.is_some();
        if final_fit && !self.finish_resize() {
            return;
        }
        if !self.c.valid() || GetParent(self.c.h) != self.frame {
            return;
        }
        let active = selected && IsIconic(self.main) == 0 && IsWindowVisible(self.main) != 0;
        if !active {
            self.wechat_mask = None;
            self.work_repaint = false;
        }
        // Keep background clients untouched during same-scale resizes.
        // A minimized main window has no useful target rectangle.
        let minimized = IsIconic(self.main) != 0;
        let dpi = if minimized && self.last_size.2 != 0 {
            self.last_size.2
        } else {
            placement::layout_scale(self.main) as u32
        };
        let (width, height) = if !active && self.last_size.0 > 0 && self.last_size.2 == dpi {
            (self.last_size.0, self.last_size.1)
        } else {
            ((r.right - r.left).max(1), (r.bottom - r.top).max(1))
        };
        // A client may try to minimize its own frame independently.
        let child_minimized = active && supported(self.c.kind) && IsIconic(self.c.h) != 0;
        let changed = self.shown != active || child_minimized;
        let resize = self.last_size != (width, height, dpi);
        let origin = if active { (r.left, r.top) } else { (0, 0) };
        if !changed && !resize && origin == self.last_origin && (!active || self.frame_matches(r)) {
            // A snapped window can have the same dimensions as the maximized
            // one. Refresh only the host clip, without resizing the client.
            if active
                && !self.clip_matches(width, height, dpi)
                && self.clip(true, width, height, dpi, None)
            {
                self.chrome.retry();
                InvalidateRect(self.main, null(), 0);
                RedrawWindow(
                    self.frame,
                    null(),
                    null_mut(),
                    RDW_INVALIDATE | RDW_NOERASE | RDW_ALLCHILDREN,
                );
            }
            // The last child resize can still be in flight even if this
            // frame already has the requested size. Never wait for a
            // synchronous pin on the interactive path in that case.
            if self.reflow.is_none() {
                self.pin(!final_fit);
            }
            return;
        }
        if self.shown && !active {
            self.remember_focus();
            self.focus_checks.set(0);
            self.activate_app(false);
            if GetForegroundWindow() == self.main {
                SetFocus(self.main);
            }
        }
        if !active && self.c.kind >= 5 {
            self.shown = false;
            ShowWindow(self.frame, SW_HIDE);
            return;
        }
        let container = if active {
            self.main
        } else {
            self.parking_window(width, height)
        };
        if container.is_null() {
            self.shown = false;
            ShowWindow(self.frame, SW_HIDE);
            return;
        }
        if GetParent(self.frame) != container {
            ShowWindow(self.frame, SW_HIDE);
            SetParent(self.frame, container);
            if GetParent(self.frame) != container {
                self.shown = false;
                self.last_size = (0, 0, 0);
                self.wechat_mask = None;
                return;
            }
        }
        if active && !self.park.is_null() {
            ShowWindow(self.park, SW_HIDE);
        }
        if child_minimized && IsHungAppWindow(self.c.h) == 0 {
            ShowWindow(self.c.h, SW_SHOWNOACTIVATE);
        }
        self.shown = active;
        if active && changed {
            self.watch.urgent = true;
            self.focus_checks.set(3);
        }
        // During a same-DPI resize this visible child is already parented,
        // shown and in the right Z order. Re-applying SWP_FRAMECHANGED and
        // SWP_SHOWWINDOW can synchronously rebuild its non-client area.
        // Keep the original path for activation, DPI changes and recovery.
        let simple = resizing
            && active
            && !changed
            && resize
            && self.last_size.2 == dpi
            && IsWindowVisible(self.c.h) != 0
            && IsWindowVisible(self.frame) != 0;
        #[cfg(all(test, feature = "live-check"))]
        let t0 = std::time::Instant::now();
        if !simple && !self.finish_resize() {
            return;
        }
        let (x, y) = origin;
        let flags = SWP_NOACTIVATE
            | SWP_DEFERERASE
            | if simple {
                SWP_NOZORDER | SWP_NOOWNERZORDER
            } else {
                SWP_SHOWWINDOW
            };
        if SetWindowPos(
            self.frame,
            HWND_TOP,
            x,
            y,
            width,
            height,
            flags | if simple { SWP_NOSENDCHANGING } else { 0 },
        ) == 0
        {
            self.last_size = (0, 0, 0);
            self.wechat_mask = None;
            return;
        }
        self.last_size = (width, height, dpi);
        self.last_origin = origin;
        if active && !simple && GetDpiForWindow(self.frame) != GetDpiForWindow(self.main) {
            self.correct_rounding();
        }
        #[cfg(all(test, feature = "live-check"))]
        let t1 = std::time::Instant::now();
        // A cross-process resize may finish later. During motion, reuse the
        // last margins at this scale and never wait for the client.
        let probe = active && self.c.kind == 0 && !resizing;
        if !probe {
            self.clip(active, width, height, dpi, None);
        }
        if self.chrome.profile == chrome::Profile::WeCom {
            self.work_header.invalidate();
            if active && !simple {
                self.work_header.prime(self.frame, self.main, width);
            }
        }
        #[cfg(all(test, feature = "live-check"))]
        let t2 = std::time::Instant::now();
        let deferred = simple && supported(self.c.kind) && {
            if self.reflow.is_none() {
                self.reflow = resize::Reflow::new(self);
            }
            self.reflow.as_ref().is_some_and(resize::Reflow::request)
        };
        if !deferred {
            let old = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(self.frame));
            let mut area: RECT = zeroed();
            GetClientRect(self.frame, &mut area);
            let child_flags = flags
                | SWP_ASYNCWINDOWPOS
                | if !simple && (changed || resize) {
                    SWP_FRAMECHANGED
                } else {
                    0
                };
            SetWindowPos(
                self.c.h,
                self.work_header.insert_after(),
                0,
                0,
                (area.right).max(1),
                (area.bottom).max(1),
                child_flags,
            );
            if !old.is_null() {
                SetThreadDpiAwarenessContext(old);
            }
        }
        if probe {
            let measured = wechat::measure(self.c.h, self.frame, dpi);
            self.clip(true, width, height, dpi, measured);
        }
        #[cfg(all(test, feature = "live-check"))]
        let t3 = std::time::Instant::now();
        self.last_fit = Some(std::time::Instant::now());
        if !simple && active && (changed || resize) {
            self.chrome.retry();
            if changed && self.c.kind == 4 {
                self.suppress_ghosts();
            }
            RedrawWindow(
                self.frame,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_NOERASE | RDW_ALLCHILDREN,
            );
        }
        #[cfg(all(test, feature = "live-check"))]
        if resizing {
            RESIZE_COST.with(|c| {
                c.borrow_mut().push([
                    (t1 - t0).as_micros(),
                    (t2 - t1).as_micros(),
                    (t3 - t2).as_micros(),
                    t0.elapsed().as_micros(),
                ])
            });
        }
    }
    // During a rail transition the child fills the widest viewport. Move
    // the frame and adjust its clip only. Growing the client once *before*
    // collapse keeps the newly exposed right edge covered.
    pub(super) unsafe fn slide_to(&mut self, left: i32, right: i32, d: i32) -> bool {
        if !self.shown
            || !self.c.valid()
            || GetParent(self.c.h) != self.frame
            || GetParent(self.frame) != self.main
            || self.last_size.1 <= 0
            || self.last_size.2 != d as u32
        {
            return false;
        }
        let (prev, top) = self.last_origin;
        let full = right - sidebar::NARROW * d / 96;
        let h = self.last_size.1;
        if self.last_size.0 != full {
            self.layout(
                RECT {
                    left: prev,
                    top,
                    right: prev + full,
                    bottom: top + h,
                },
                true,
            );
            if self.last_size.0 != full || !self.shown {
                return false;
            }
        }
        // Copying the old pixels during a cross-process move can block
        // the next sidebar frame. Move first and let the client service
        // one coalesced paint on its own queue. No synchronous redraw.
        if SetWindowPos(
            self.frame,
            null_mut(),
            left,
            top,
            0,
            0,
            SWP_NOREDRAW
                | SWP_NOSIZE
                | SWP_NOACTIVATE
                | SWP_NOZORDER
                | SWP_NOOWNERZORDER
                | SWP_NOSENDCHANGING
                | SWP_DEFERERASE,
        ) == 0
        {
            return false;
        }
        self.last_origin = (left, top);
        self.clip(true, right - left, h, d as u32, None);
        RedrawWindow(
            self.frame,
            null(),
            null_mut(),
            RDW_INVALIDATE | RDW_NOERASE | RDW_ALLCHILDREN,
        ) != 0
    }
    // A system-aware frame on a negative-origin monitor can be rounded
    // when Windows converts back to physical pixels. Read the result once
    // and correct only quantization error. Keep the logical target intact.
    unsafe fn correct_rounding(&self) {
        let (x, y) = self.last_origin;
        let mut target = POINT { x, y };
        let mut r: RECT = zeroed();
        if ClientToScreen(self.main, &mut target) == 0 || GetWindowRect(self.frame, &mut r) == 0 {
            return;
        }
        let (dx, dy) = (target.x - r.left, target.y - r.top);
        if (dx != 0 || dy != 0) && dx.abs() <= 1 && dy.abs() <= 1 {
            SetWindowPos(
                self.frame,
                null_mut(),
                x + dx,
                y + dy,
                0,
                0,
                SWP_NOSIZE
                    | SWP_NOACTIVATE
                    | SWP_NOZORDER
                    | SWP_NOOWNERZORDER
                    | SWP_NOSENDCHANGING
                    | SWP_DEFERERASE,
            );
        }
    }
    // A system-aware frame translated with a per-monitor parent can
    // accumulate a pixel of rounding on odd moves. Move our own frame
    // only when its physical origin actually changed within the host.
    pub(crate) unsafe fn anchor(&self) {
        if !self.shown
            || self.frame.is_null()
            || GetParent(self.frame) != self.main
            || IsIconic(self.main) != 0
            || self.last_size.0 <= 0
        {
            return;
        }
        let (x, y) = self.last_origin;
        let mut wanted = POINT { x, y };
        let mut actual: RECT = zeroed();
        if ClientToScreen(self.main, &mut wanted) == 0
            || GetWindowRect(self.frame, &mut actual) == 0
            || (wanted.x == actual.left && wanted.y == actual.top)
        {
            return;
        }
        SetWindowPos(
            self.frame,
            null_mut(),
            x,
            y,
            0,
            0,
            SWP_NOSIZE
                | SWP_NOACTIVATE
                | SWP_NOZORDER
                | SWP_NOOWNERZORDER
                | SWP_NOSENDCHANGING
                | SWP_DEFERERASE,
        );
        if GetDpiForWindow(self.frame) != GetDpiForWindow(self.main) {
            self.correct_rounding();
        }
    }
    // Native clients can move without any change to our size. Compare
    // both screen rectangles in one DPI context. Never touch pop-ups,
    // detached clients, keyboard focus or Z order.
    unsafe fn pin(&mut self, allow_panel: bool) {
        let h = self.c.h;
        if self.reflow.is_some()
            || !supported(self.c.kind)
            || !self.c.valid()
            || GetParent(h) != self.frame
            || self.last_size.0 == 0
            || IsIconic(h) != 0
            || IsWindowVisible(h) == 0
            || (self.shown && (IsIconic(self.main) != 0 || GetParent(self.frame) != self.main))
            || (!self.shown && (self.park.is_null() || GetParent(self.frame) != self.park))
        {
            return;
        }
        if self.shown && !allow_panel {
            self.anchor();
        }
        let mut client: RECT = zeroed();
        let mut frame: RECT = zeroed();
        // Get both rectangles in one snapshot instead of doing an extra
        // cross-process query on every maintenance tick. Qt can change
        // its client margins without moving the outer HWND at all.
        let snapshot = if self.shown && self.c.kind == 0 {
            wechat::snapshot(h)
        } else {
            None
        };
        if let Some(info) = &snapshot {
            client = info.rcWindow;
        } else if GetWindowRect(h, &mut client) == 0 {
            return;
        }
        if GetWindowRect(self.frame, &mut frame) == 0 {
            return;
        }
        let displaced = client.left != frame.left || client.top != frame.top;
        let dw = (client.right - client.left) - (frame.right - frame.left);
        let dh = (client.bottom - client.top) - (frame.bottom - frame.top);
        let resize = dw.unsigned_abs() > 1 || dh.unsigned_abs() > 1;
        if !displaced && !resize {
            // A client-side move can leave copies of the old surface behind.
            // Repaint once, after the asynchronous alignment has completed.
            if std::mem::take(&mut self.work_repaint) && self.shown {
                RedrawWindow(
                    self.frame,
                    null(),
                    null_mut(),
                    RDW_INVALIDATE | RDW_NOERASE | RDW_ALLCHILDREN,
                );
            }
            if let Some(info) = snapshot {
                let (width, height, dpi) = self.last_size;
                let measured = wechat::insets(frame, &info, dpi);
                let prior = self.wechat_insets();
                if self.clip(true, width, height, dpi, measured) {
                    // The async client resize just completed, or Qt
                    // re-evaluated its non-client area. Expose the host
                    // background and repaint any newly visible child pixels.
                    if self.wechat_insets() != prior {
                        self.chrome.retry();
                    }
                    InvalidateRect(self.main, null(), 0);
                    RedrawWindow(
                        self.frame,
                        null(),
                        null_mut(),
                        RDW_INVALIDATE | RDW_NOERASE | RDW_ALLCHILDREN,
                    );
                }
            }
            return;
        }
        // Offer a genuine WeCom side-panel request to fit_panel first.
        if allow_panel
            && self.c.kind == 4
            && self.shown
            && !displaced
            && dh.unsigned_abs() <= 1
            && (49..1200).contains(&dw)
        {
            return;
        }
        if self.last_fit.is_some_and(|t| t.elapsed().as_millis() < 50) || IsHungAppWindow(h) != 0 {
            return;
        }
        let previous = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(self.frame));
        let mut r: RECT = zeroed();
        if GetClientRect(self.frame, &mut r) != 0 && r.right > 0 && r.bottom > 0 {
            let repair = displaced && self.shown && self.c.kind == 4;
            let flags = SWP_NOACTIVATE
                | SWP_NOZORDER
                | SWP_NOOWNERZORDER
                | SWP_ASYNCWINDOWPOS
                | SWP_DEFERERASE
                | if repair { SWP_NOCOPYBITS } else { 0 }
                | if resize { 0 } else { SWP_NOSIZE };
            self.last_fit = Some(std::time::Instant::now());
            if SetWindowPos(h, null_mut(), 0, 0, r.right, r.bottom, flags) != 0 && repair {
                self.work_repaint = true;
            }
        }
        if !previous.is_null() {
            SetThreadDpiAwarenessContext(previous);
        }
    }
    unsafe fn valid_child(&self, h: HWND) -> bool {
        !h.is_null() && IsChild(self.c.h, h) != 0 && pid(h) == self.c.pid && IsWindowEnabled(h) != 0
    }
    pub unsafe fn remember_focus(&mut self) {
        let mut info: GUITHREADINFO = zeroed();
        info.cbSize = size_of::<GUITHREADINFO>() as _;
        if self.c.valid()
            && GetGUIThreadInfo(GetWindowThreadProcessId(self.c.h, null_mut()), &mut info) != 0
            && self.valid_child(info.hwndFocus)
        {
            self.focus = info.hwndFocus;
        }
    }
    pub unsafe fn activate_app(&self, on: bool) {
        if self.c.kind == 4 && self.c.valid() && self.activated.replace(on) != on {
            PostMessageW(
                self.c.h,
                WM_ACTIVATEAPP,
                on as usize,
                GetCurrentThreadId() as _,
            );
            // WM_ACTIVATE would reach DefWindowProc after SetFocus and move
            // keyboard input back to the client frame instead of its editor.
            // Activation here belongs to the top-level Strata window.
            if on {
                self.focus_checks.set(3);
            }
        }
    }
    unsafe fn eligible_for_focus(&self) -> bool {
        self.shown
            && GetForegroundWindow() == self.main
            && IsIconic(self.main) == 0
            && IsIconic(self.c.h) == 0
            && self.c.valid()
            && GetParent(self.c.h) == self.frame
            && GetParent(self.frame) == self.main
            && IsWindowVisible(self.c.h) != 0
            && IsWindowEnabled(self.c.h) != 0
            && IsHungAppWindow(self.c.h) == 0
    }
    pub unsafe fn activate(&self) {
        self.focus_checks.set(3);
        if !self.eligible_for_focus() {
            return;
        }
        self.activate_app(true);
        self.focus_client();
    }
    unsafe fn focus_client(&self) {
        let current = GetFocus();
        if self.valid_child(current) {
            return;
        }
        let h = self.c.h;
        let target = if self.valid_child(self.focus) && IsWindowVisible(self.focus) != 0 {
            self.focus
        } else {
            h
        };
        if current == target {
            return;
        }
        // SetParent normally already joins the input queues. Explicitly
        // detaching such a queue while an IME owns the caret breaks WeCom.
        SetFocus(target);
        let focused = GetFocus();
        if focused == h || self.valid_child(focused) {
            return;
        }
        let to = GetWindowThreadProcessId(target, null_mut());
        let me = GetCurrentThreadId();
        if to != 0 && to != me && AttachThreadInput(me, to, 1) != 0 {
            SetFocus(target);
            AttachThreadInput(me, to, 0);
        }
    }
    // Repairs a failed activation after the child processed SWP_ASYNCWINDOWPOS.
    // A real child focus, a popup, or a user-initiated drag always takes precedence.
    unsafe fn verify_focus(&mut self, can_repair: bool, parked_focus: HWND) {
        let attempts = self.focus_checks.get();
        if !self.shown || !self.c.valid() {
            return;
        }
        let focus = GetFocus();
        if self.valid_child(focus) {
            self.focus = focus;
            self.focus_checks.set(0);
            return;
        }
        // WeCom has a custom editor within the root HWND. After restoring,
        // it can leave the caret displayed while focus is still on Strata.
        // Restore only an unclaimed host focus, never a real sibling control.
        let host_focus = focus.is_null()
            || focus == self.main
            || focus == self.frame
            || (self.c.kind == 4 && focus == parked_focus);
        if attempts == 0 && !(self.c.kind == 4 && can_repair && host_focus) {
            return;
        }
        self.focus_checks.set(attempts.saturating_sub(1));
        if !can_repair
            || !self.eligible_for_focus()
            || !GetCapture().is_null()
            || GetKeyState(VK_LBUTTON as i32) < 0
        {
            return;
        }
        if host_focus {
            self.activate_app(true);
            self.focus_client();
        }
    }
    // Only undo a hide known to originate from a WeChat capture round trip.
    pub unsafe fn resume_capture(&mut self) {
        if self.c.kind == 0 && self.c.valid() && GetParent(self.c.h) == self.frame {
            if GetWindowLongW(self.c.h, GWL_STYLE) as u32 & WS_VISIBLE == 0 {
                ShowWindowAsync(self.c.h, SW_SHOWNOACTIVATE);
            }
            self.wechat_mask = None;
            self.last_size = (0, 0, 0);
        }
    }
    pub unsafe fn restore(&mut self) -> bool {
        if !self.finish_resize() {
            return false;
        }
        if self.frame.is_null() {
            return true;
        }
        let h = self.c.h;
        let parent = GetParent(h);
        if self.c.valid()
            && (parent.is_null() || parent == GetDesktopWindow() || parent == self.frame)
            && detect::process_time(self.c.pid).is_none_or(|time| time == self.c.start)
        {
            if parent == self.frame {
                self.activate_app(false);
                ShowWindow(h, SW_HIDE);
                SetParent(h, null_mut());
                if GetParent(h) == self.frame {
                    ShowWindow(h, SW_SHOWNOACTIVATE);
                    return false;
                }
            }
            // Until WS_CHILD is cleared GetParent can still be the desktop.
            let parent = GetParent(h);
            if !parent.is_null() && parent != GetDesktopWindow() {
                return false;
            }
            // Placement, rather than stale WS_MINIMIZE/WS_MAXIMIZE bits, drives
            // the transition back to the client's saved presentation state.
            if !style(
                h,
                GWL_STYLE,
                self.style & !(WS_MINIMIZE | WS_MAXIMIZE | WS_VISIBLE),
            ) || !style(h, GWL_EXSTYLE, self.ex)
            {
                return false;
            }
            let flags = SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE;
            let mut monitor: MONITORINFO = zeroed();
            monitor.cbSize = size_of::<MONITORINFO>() as _;
            let normal = self.ding_rect.filter(|r| {
                GetMonitorInfoW(MonitorFromRect(r, MONITOR_DEFAULTTONULL), &mut monitor) != 0
            });
            if let Some(r) = normal {
                let desktop = (
                    GetSystemMetrics(SM_CXVIRTUALSCREEN),
                    GetSystemMetrics(SM_CYVIRTUALSCREEN),
                );
                let [x, y, w, height] = ding_bounds(r, desktop, monitor.rcWork, self.last_size);
                if SetWindowPos(h, null_mut(), x, y, w, height, flags | SWP_SHOWWINDOW) == 0
                    && self.c.valid()
                {
                    return false;
                }
            } else {
                SetWindowPos(h, null_mut(), 0, 0, 0, 0, flags | SWP_NOMOVE | SWP_NOSIZE);
                if SetWindowPlacement(h, &self.place) == 0 && self.c.valid() {
                    return false;
                }
            }
            if IsWindowVisible(h) == 0 {
                ShowWindowAsync(h, SW_SHOWNOACTIVATE);
            }
        }
        self.listener = Default::default();
        for (ghost, class, owner) in self.ghosts.drain(..) {
            if pid(ghost) != self.c.pid || detect::class(ghost) != class || !self.c.valid() {
                continue;
            }
            let actual = GetWindow(ghost, GW_OWNER);
            if self.c.kind == 4
                && class == "TitleBarWindow"
                && (actual == self.main || !self.park.is_null() && actual == self.park)
                && GetWindowLongW(ghost, GWL_STYLE) as u32 & WS_CHILD == 0
                && GetParent(h).is_null()
            {
                // Windows must not destroy a client-owned caption when our
                // main or parking HWND goes away after a successful detach.
                SetWindowLongPtrW(ghost, GWLP_HWNDPARENT, h as isize);
            }
            let restored_owner = GetWindow(ghost, GW_OWNER);
            if (restored_owner == owner || restored_owner == h)
                && (self.c.kind != 4 || IsIconic(h) == 0)
            {
                ShowWindowAsync(ghost, SW_SHOWNOACTIVATE);
            }
        }
        self.work_header.close();
        DestroyWindow(self.frame);
        if !self.park.is_null() {
            DestroyWindow(self.park);
            self.park = null_mut()
        }
        self.frame = null_mut();
        true
    }
}

#[test]
fn ding_restores_the_normal_rect_and_bounds_both_axes_of_a_runaway_surface() {
    let work = RECT {
        left: 0,
        top: 0,
        right: 3000,
        bottom: 1904,
    };
    let normal = RECT {
        left: 121,
        top: 68,
        right: 2071,
        bottom: 1608,
    };
    let huge = RECT {
        left: 0,
        top: 0,
        right: 7552,
        bottom: 5272,
    };
    let fit = |r, desktop| ding_bounds(r, desktop, work, (1888, 1540, 192));
    assert_eq!(fit(normal, (3000, 2000)), [121, 68, 1950, 1540]);
    assert_eq!(fit(huge, (3000, 2000)), [0, 0, 1888, 1540]);
    assert_eq!(fit(huge, (8000, 6000)), [0, 0, 7552, 5272]);
}

#[test]
fn retired_clients_never_enter_other_windows() {
    for exe in [
        "QQ.exe",
        "QQNT.exe",
        "Lark.exe",
        "Feishu.exe",
        "Strata.exe",
        "FocusWindow.exe",
    ] {
        assert!(excluded(exe));
        assert!(platform_for(exe).is_none());
    }
    for (file, kind) in [("WXWork.exe", 4), ("WeChat.exe", 0), ("DingTalk.exe", 3)] {
        assert_eq!(platform_for(file), Some(kind));
        assert!(!excluded(file));
    }
    assert!(!supported(1) && !supported(2));
}
impl Drop for Hosted {
    fn drop(&mut self) {
        unsafe {
            self.restore();
        }
    }
}
impl Candidate {
    pub fn identity(&self) -> (usize, u32, u64) {
        (self.h as usize, self.pid, self.start)
    }
    pub unsafe fn valid(&self) -> bool {
        IsWindow(self.h) != 0 && pid(self.h) == self.pid
    }
    pub fn platform(&self) -> &str {
        APPS.get(self.kind).map(|a| a.0).unwrap_or(&self.exe)
    }
}

// Class and ownership are checked together. An independent WeCom dialog
// may have its own TitleBarWindow, which must remain visible.
unsafe extern "system" fn ghost(h: HWND, p: LPARAM) -> BOOL {
    let v = &mut *(p as *mut Hosted);
    if h == v.c.h || pid(h) != v.c.pid || IsWindowVisible(h) == 0 {
        return 1;
    }
    let owner = GetWindow(h, GW_OWNER);
    let class = detect::class(h);
    let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
    let host_owned_title = if v.c.kind == 4
        && class == "TitleBarWindow"
        && (owner == v.main || !v.park.is_null() && owner == v.park)
        && GetWindowLongW(h, GWL_STYLE) as u32 & WS_CHILD == 0
    {
        let mut bar: RECT = zeroed();
        let mut content: RECT = zeroed();
        GetWindowRect(h, &mut bar) != 0
            && GetWindowRect(v.c.h, &mut content) != 0
            && companion::hosted_title(bar, content, GetDpiForWindow(v.c.h).max(96) as i32, ex)
    } else {
        false
    };
    if !owner.is_null() && owner != v.c.h && !host_owned_title {
        return 1;
    }
    let nearby = if owner.is_null() && v.c.kind == 3 {
        let mut r: RECT = zeroed();
        let mut current: RECT = zeroed();
        GetWindowRect(v.c.h, &mut current);
        let margin = 36 * GetDpiForWindow(h).max(96) as i32 / 96;
        GetWindowRect(h, &mut r) != 0
            && [current, v.place.rcNormalPosition].iter().any(|target| {
                r.left.abs_diff(target.left) < margin as u32
                    && r.top.abs_diff(target.top) < margin as u32
                    && r.right.abs_diff(target.right) < margin as u32
                    && r.bottom.abs_diff(target.bottom) < margin as u32
            })
    } else {
        false
    };
    if companion::candidate(
        v.c.kind,
        &class,
        ex,
        owner == v.c.h || host_owned_title,
        nearby,
    ) {
        if !v.ghosts.iter().any(|(wnd, _, _)| *wnd == h) {
            v.ghosts.push((h, class, owner));
        }
        ShowWindowAsync(h, SW_HIDE);
    }
    1
}
impl Hosted {
    #[cfg(all(test, feature = "live-check"))]
    pub(crate) unsafe fn safely_parked(&self) -> bool {
        let mut rect: RECT = zeroed();
        if !self.parked()
            || GetParent(self.frame) != self.park
            || GetWindowRect(self.frame, &mut rect) == 0
        {
            return false;
        }
        if rect.right <= GetSystemMetrics(SM_XVIRTUALSCREEN) {
            return true;
        }
        let mut r: RECT = zeroed();
        matches!(self.c.kind, 0 | 4)
            && invisible_park(self.park)
            && GetWindowRect(self.park, &mut r) != 0
            && r.left == rect.left
            && r.top == rect.top
            && r.right - r.left <= 168 * 5
            && r.bottom - r.top <= 216 * 5
            && GetForegroundWindow() != self.park
    }
    pub(crate) fn parked(&self) -> bool {
        !self.shown && !self.park.is_null()
    }
    pub fn watches(&self, key: usize, h: HWND) -> bool {
        self.c.h == h && self.listener.accepts(key)
    }
    pub fn accepts_companion(&self, key: usize, h: HWND) -> bool {
        self.listener.accepts(key)
            && !h.is_null()
            && self.c.h != h
            && unsafe { pid(h) == self.c.pid }
    }
    pub unsafe fn new_companion(&mut self, key: usize, h: HWND) {
        if self.listener.accepts(key) && self.c.valid() && GetParent(self.c.h) == self.frame {
            ghost(h, self as *mut _ as _);
        }
    }
    unsafe fn suppress_ghosts(&mut self) {
        EnumWindows(Some(ghost), self as *mut _ as _);
    }
    /// Re-check only the active, hosted client. Some WeCom popups appear
    /// before positioning, and a SHOW notification may be too early to match.
    pub unsafe fn guard_wecom_frame(&mut self) -> bool {
        if self.c.kind != 4
            || !self.shown
            || !self.c.valid()
            || GetParent(self.c.h) != self.frame
            || GetParent(self.frame) != self.main
            || IsIconic(self.main) != 0
            || IsWindowVisible(self.main) == 0
        {
            return false;
        }
        if IsIconic(self.c.h) != 0 {
            return IsHungAppWindow(self.c.h) == 0;
        }
        if self.chrome.profile == chrome::Profile::WeCom && self.reflow.is_none() {
            self.work_header.service(self.frame, &self.c, self.main);
        }
        if GetForegroundWindow() == self.main {
            let mut rr: RECT = zeroed();
            if GetWindowRect(self.main, &mut rr) != 0 {
                let d = placement::layout_scale(self.main);
                let at = WindowFromPoint(POINT {
                    x: rr.right - 90 * d / 96,
                    y: rr.top + 12 * d / 96,
                });
                if !at.is_null()
                    && at != self.main
                    && pid(at) == self.c.pid
                    && detect::class(at) == "TitleBarWindow"
                {
                    ghost(at, self as *mut _ as _);
                }
            }
        }
        false
    }
    // Only the embedded main frame may request extra space. Leave top-level dialogs alone.
    pub unsafe fn requested_width(&self) -> Option<i32> {
        if self.reflow.is_some()
            || self.c.kind != 4
            || !self.shown
            || !self.c.valid()
            || GetParent(self.c.h) != self.frame
        {
            return None;
        }
        let mut child: RECT = zeroed();
        let mut frame: RECT = zeroed();
        GetWindowRect(self.c.h, &mut child);
        GetWindowRect(self.frame, &mut frame);
        if child.left != frame.left
            || child.top != frame.top
            || child.bottom.abs_diff(frame.bottom) > 1
            || self.last_fit.is_some_and(|t| t.elapsed().as_millis() < 120)
        {
            return None;
        }
        let delta = child.right - child.left - (frame.right - frame.left);
        (delta > 48 && delta < 1200).then_some(delta)
    }
}
impl App {
    pub(super) unsafe fn frame_outdated(&self) -> bool {
        if self.page != 0
            || self.extra.slide.is_some()
            || self.extra.motion.active
            || self.extra.presence.hidden.is_some()
            || IsIconic(self.h) != 0
            || IsWindowVisible(self.h) == 0
        {
            return false;
        }
        let Some(v) = self.items.get(self.selected) else {
            return false;
        };
        let mut r: RECT = zeroed();
        if v.resizing() || GetClientRect(self.h, &mut r) == 0 {
            return false;
        }
        let dpi = self.dpi();
        r.left = self.side() * dpi / 96;
        r.top = v.chrome.profile.frame_top(dpi);
        !v.shown
            || v.last_size.2 != dpi as u32
            || !v.frame_matches(r)
            || !v.clip_matches(r.right - r.left, r.bottom - r.top, dpi as u32)
    }
    pub unsafe fn align_clients(&mut self, changed: Option<(usize, HWND)>) {
        if self.extra.motion.active
            || self.extra.slide.is_some()
            || self.extra.presence.hidden.is_some()
        {
            return;
        }
        if changed.is_none() && self.frame_outdated() {
            self.layout(false);
        }
        for v in &mut self.items {
            if changed.is_none_or(|(key, h)| v.watches(key, h)) {
                v.pin(changed.is_some());
            }
        }
    }
    pub unsafe fn service_client_frame(&mut self) {
        if self.page != 0
            || self.extra.motion.active
            || self.extra.slide.is_some()
            || self.extra.presence.hidden.is_some()
        {
            return;
        }
        if self
            .items
            .iter()
            .any(|item| item.reflow.as_ref().is_some_and(resize::Reflow::finished))
        {
            self.layout(false);
        }
        let free = self.extra.drag.is_none()
            && self.extra.focus.is_none()
            && self.extra.fly.window.is_null();
        // A previously selected client can complete its activation after it
        // moved off screen. Only accept a focus under our own parking HWND,
        // never a dialog or an unrelated window from that same process.
        let focus = GetFocus();
        let parked_focus = if free
            && !focus.is_null()
            && focus != self.h
            && self
                .items
                .get(self.selected)
                .is_some_and(|v| v.c.kind == 4 && focus != v.c.h)
            && self.items.iter().any(|other| {
                !other.shown
                    && !other.park.is_null()
                    && GetAncestor(focus, GA_ROOT) == other.park
                    && GetParent(other.frame) == other.park
                    && (focus == other.frame || IsChild(other.frame, focus) != 0)
            }) {
            focus
        } else {
            null_mut()
        };
        let Some(v) = self.items.get_mut(self.selected) else {
            return;
        };
        if v.guard_wecom_frame()
            || (v.shown
                && supported(v.c.kind)
                && v.c.valid()
                && GetParent(v.c.h) == v.frame
                && IsIconic(v.c.h) != 0
                && IsHungAppWindow(v.c.h) == 0)
        {
            self.layout(free);
        } else {
            v.pin(true);
            v.verify_focus(free, parked_focus);
        }
    }
    pub unsafe fn fit_panel(&self) -> bool {
        if self.page != 0
            || self.extra.motion.active
            || self.extra.slide.is_some()
            || IsZoomed(self.h) != 0
            || GetForegroundWindow() != self.h
        {
            return false;
        }
        if let Some(delta) = self
            .items
            .get(self.selected)
            .and_then(|v| v.requested_width())
        {
            let mut m: MONITORINFO = zeroed();
            m.cbSize = size_of::<MONITORINFO>() as _;
            let mut r = zeroed();
            GetWindowRect(self.h, &mut r);
            if GetMonitorInfoW(MonitorFromWindow(self.h, MONITOR_DEFAULTTONEAREST), &mut m) == 0 {
                return false;
            }
            let width = (r.right - r.left + delta).min(m.rcWork.right - m.rcWork.left);
            if width > r.right - r.left {
                return SetWindowPos(
                    self.h,
                    null_mut(),
                    r.left.min(m.rcWork.right - width),
                    r.top,
                    width,
                    r.bottom - r.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                ) != 0;
            }
        }
        false
    }
}
