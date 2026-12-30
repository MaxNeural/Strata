use super::*;
use std::time::Instant;
use windows_sys::Win32::UI::Input::Ime::*;
unsafe extern "system" fn ime_window(h: HWND, v: LPARAM) -> BOOL {
    let (thread, found) = &mut *(v as *mut (u32, bool));
    if IsWindowVisible(h) == 0 {
        return 1;
    }
    let cls = detect::class(h).to_lowercase();
    if ![
        "candidate",
        "imecandidate",
        "imeui",
        "pinyincandidate",
        "ime_ui",
        "msctfime ui",
        "sohuinput",
        "weaselpanel",
    ]
    .iter()
    .any(|x| cls.contains(x))
    {
        return 1;
    }
    let owner = GetWindow(h, GW_OWNER);
    if GetWindowThreadProcessId(h, null_mut()) == *thread
        || !owner.is_null() && GetWindowThreadProcessId(owner, null_mut()) == *thread
        || cls.contains("candidate")
        || cls == "weaselpanel"
    {
        let mut r = zeroed();
        GetWindowRect(h, &mut r);
        if r.right - r.left > 20 && r.bottom - r.top > 8 {
            *found = true;
            return 0;
        }
    }
    1
}
pub unsafe fn composing(focus: HWND) -> bool {
    let im = ImmGetContext(focus);
    if !im.is_null() {
        // Query the size only. No composition string or typed text is read.
        let busy = ImmGetCompositionStringW(im, GCS_COMPSTR, null_mut(), 0) > 0;
        ImmReleaseContext(focus, im);
        if busy {
            return true;
        }
    }
    let default = ImmGetDefaultIMEWnd(focus);
    if default.is_null() {
        return false;
    }
    let mut open = 0;
    if SendMessageTimeoutW(
        default,
        WM_IME_CONTROL,
        5,
        0,
        SMTO_ABORTIFHUNG | SMTO_BLOCK,
        12,
        &mut open,
    ) == 0
    {
        return true;
    }
    if open == 0 {
        return false;
    }
    let mut check = (GetWindowThreadProcessId(focus, null_mut()), false);
    EnumWindows(Some(ime_window), &mut check as *mut _ as _);
    // With an open input method and no shared input context, err on the side of
    // leaving Esc with the client.
    check.1 || im.is_null()
}

unsafe extern "system" fn capture_window(h: HWND, data: LPARAM) -> BOOL {
    let (process, found) = &mut *(data as *mut (u32, bool));
    if pid(h) != *process || IsWindowVisible(h) == 0 {
        return 1;
    }
    let class = detect::class(h).to_lowercase();
    if [
        "screenshot",
        "screencap",
        "snipping",
        "snapwindow",
        "capturewnd",
        "screensnap",
    ]
    .iter()
    .any(|s| class.contains(s))
    {
        *found = true;
        return 0;
    }
    if class.contains("qwindow") && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 {
        let mut r = zeroed();
        GetWindowRect(h, &mut r);
        let mut m: MONITORINFO = zeroed();
        m.cbSize = size_of::<MONITORINFO>() as _;
        if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m) != 0
            && r.left <= m.rcMonitor.left
            && r.right >= m.rcMonitor.right
            && r.top <= m.rcMonitor.top
            && r.bottom >= m.rcMonitor.bottom
        {
            *found = true;
            return 0;
        }
    }
    1
}
unsafe fn capture(id: u32) -> bool {
    let mut check = (id, false);
    EnumWindows(Some(capture_window), &mut check as *mut _ as _);
    check.1
}
#[derive(Default)]
pub struct Presence {
    pub hidden: Option<(usize, Instant)>,
    visible: Option<usize>,
    missing: u8,
}
impl App {
    pub unsafe fn end_capture(&mut self) {
        if let Some((h, _)) = self.extra.presence.hidden.take() {
            if let Some(v) = self.items.iter_mut().find(|v| v.c.h as usize == h) {
                v.resume_capture();
            }
            self.extra.presence.visible = None;
            self.extra.presence.missing = 0;
        }
    }
    pub unsafe fn watch_presence(&mut self) {
        if let Some((h, t)) = self.extra.presence.hidden {
            let active = self
                .items
                .iter()
                .find(|v| v.c.h as usize == h && v.c.valid());
            if active.is_none_or(|v| {
                GetWindowLongW(v.c.h, GWL_STYLE) as u32 & WS_VISIBLE != 0
                    || t.elapsed().as_secs() > 1 && !capture(v.c.pid)
            }) || t.elapsed().as_secs() > 60
            {
                self.end_capture();
                ShowWindow(self.h, SW_SHOWNOACTIVATE);
                self.layout(false)
            }
            return;
        }
        if IsWindowVisible(self.h) == 0 || IsIconic(self.h) != 0 || self.page != 0 {
            self.extra.presence.visible = None;
            return;
        }
        let Some(v) = self.items.get(self.selected) else {
            return;
        };
        if v.c.kind != 0 || !v.c.valid() {
            self.extra.presence.visible = None;
            return;
        }
        let h = v.c.h as usize;
        if IsWindowVisible(v.c.h) != 0 {
            self.extra.presence.visible = Some(h);
            self.extra.presence.missing = 0;
            return;
        }
        if self.extra.presence.visible == Some(h) && self.extra.presence.missing < 8 {
            self.extra.presence.missing += 1;
            if capture(v.c.pid) {
                self.extra.presence.hidden = Some((h, Instant::now()));
                self.cancel_route();
                ShowWindow(self.h, SW_HIDE);
            }
        }
    }
}
