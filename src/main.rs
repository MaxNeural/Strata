#![windows_subsystem = "windows"]
use serde_json::{json, Value};
use std::{
    fs,
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::{LibraryLoader::*, Registry::*, Threading::*},
    UI::{
        Controls::{Dialogs::*, WM_MOUSELEAVE},
        HiDpi::*,
        Input::KeyboardAndMouse::*,
        Shell::*,
        WindowsAndMessaging::*,
    },
};
mod access;
mod accounts;
mod avatar;
mod badge;
mod budget;
mod caption;
mod capture;
mod chrome;
mod client;
mod companion;
mod config;
mod desktop;
mod detect;
mod diagnostic;
mod dialog;
mod digits;
mod elevation;
mod extra;
mod host;
mod input;
mod launch;
mod motion;
mod notify;
mod placement;
mod preferences;
mod releases;
mod restart;
mod shapes;
mod shell_icons;
mod shortcuts;
mod sidebar;
mod theme;
mod tray;
mod typography;
mod ui;
mod upgrade;
mod vision;
use extra::*;
use host::*;
fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
const TITLE: &str = "Strata";
const CLASS: &str = "Strata.Desktop.Host.01";
const TRAY: u32 = WM_APP + 1;
const EVENT: u32 = WM_APP + 2;
const BADGE: u32 = WM_APP + 3;
const DRAW: u32 = WM_APP + 4;
const FLY_DRAW: u32 = WM_APP + 5;
const SHELL_CHANGE: u32 = WM_APP + 6;
const TRAY_RELAY: u32 = WM_APP + 7;
const KEY_RELAY: u32 = WM_APP + 8;
const COMPANION: u32 = WM_APP + 9;
const CLIENT_GONE: u32 = WM_APP + 10;
const DIRTY_BADGE: u32 = WM_APP + 11;
const DRAW_RAIL: u32 = WM_APP + 12;
const ALIGN_CLIENT: u32 = WM_APP + 13;
const CLIENT_NOTICE: u32 = WM_APP + 14;
const FIRST_SAMPLE: u32 = WM_APP + 15;
const WORK_TITLE: u32 = WM_APP + 16;
const NOTE_FIELD: usize = 510;
// Explorer can use SendMessage, including from inside a nested modal loop.
// Never borrow App re-entrantly from the WndProc.
fn shell_messages() -> (u32, u32) {
    static M: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
    *M.get_or_init(|| unsafe {
        (
            RegisterWindowMessageW(w("TaskbarCreated").as_ptr()),
            RegisterWindowMessageW(w("TaskbarButtonCreated").as_ptr()),
        )
    })
}
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Bulk,
    Inert,
    Manage,
    Settings,
    SaveSettings,
    Select(usize),
    Attach(usize),
    Locate(usize),
    Detach(usize),
    Restore,
    All,
    Refresh,
    WakeWeixin,
    CancelLaunch,
    Tray,
    Quit,
    Launch,
    Theme(u8),
    Tab(u8),
    Filter,
    Platform(usize),
    Guard,
    Check,
    Recheck,
    LocalUpdate,
    Updates,
    Min,
    Max,
    Close,
    Edit(usize),
    Pin(usize),
    SaveNote,
    DefaultNote,
    Color(usize),
    Avatar(u8),
    Pick,
    Menu(usize),
    Auto,
    Startup,
    Hotkey,
    ClearKey,
    Unread,
    Collapse,
    Prev,
    Next,
    Back,
    Dismiss,
    HideClose,
    CombineTray,
}
struct App {
    extra: Extra,
    h: HWND,
    items: Vec<Hosted>,
    list: Vec<Candidate>,
    selected: usize,
    page: u8,
    offset: usize,
    all: bool,
    cfg: Value,
    path: PathBuf,
    status: String,
    hits: Vec<(RECT, Action)>,
    hover: Option<Action>,
    scroll: usize,
    tray: bool,
    icon: HICON,
}
use config::settings;
impl App {
    fn new(h: HWND, icon: HICON, cfg: Value, path: PathBuf) -> Self {
        Self {
            h,
            icon,
            cfg,
            path,
            extra: Extra::default(),
            items: vec![],
            list: vec![],
            selected: 0,
            page: 0,
            offset: 0,
            all: false,
            status: String::new(),
            hits: vec![],
            hover: None,
            scroll: 0,
            tray: false,
        }
    }
    fn on(&self, k: &str) -> bool {
        self.cfg[k].as_bool().unwrap_or(matches!(
            k,
            "badge" | "guard" | "hide" | "updates" | "combine_tray"
        ))
    }
    fn save(&mut self) {
        self.extra.pending_rail = None;
        if !self.persist() {
            self.status = "保存设置失败，请检查文件权限".into()
        }
    }
    fn toggle(&mut self, k: &str) {
        self.cfg[k] = json!(!self.on(k));
        self.save()
    }
    unsafe fn dpi(&self) -> i32 {
        #[cfg(all(test, feature = "live-check"))]
        if let Some(scale) = self.extra.motion.fixture_dpi {
            return scale;
        }
        placement::layout_scale(self.h)
    }
    unsafe fn side(&self) -> i32 {
        self.extra
            .slide
            .as_ref()
            .map_or_else(|| sidebar::endpoint(self.on("compact")), |s| s.width)
    }
    unsafe fn size(&self) -> (i32, i32) {
        let mut r = zeroed();
        GetClientRect(self.h, &mut r);
        (r.right * 96 / self.dpi(), r.bottom * 96 / self.dpi())
    }
    unsafe fn layout(&mut self, focus: bool) {
        self.place_windows(focus, false);
    }
    unsafe fn place_windows(&mut self, focus: bool, release: bool) {
        self.stop_sidebar();
        if IsIconic(self.h) != 0 || IsWindowVisible(self.h) == 0 {
            self.release_hidden_surfaces();
        }
        if self.extra.presence.hidden.is_some() {
            return;
        }
        if self.page == 0 {
            RemovePropW(self.h, w("FW.Modal").as_ptr());
        } else {
            SetPropW(self.h, w("FW.Modal").as_ptr(), 1usize as _);
        }
        self.sync_corners();
        SetPropW(
            self.h,
            windows_sys::core::w!("Strata.RailDips"),
            self.side() as usize as _,
        );
        let d = self.dpi();
        let mut rect = zeroed();
        GetClientRect(self.h, &mut rect);
        rect.left = self.side() * d / 96;
        let panel = self.use_surface();
        let live = self.page == 0 || panel;
        self.caption_profile().publish(self.h);
        for (i, v) in self.items.iter_mut().enumerate() {
            if live && i == self.selected {
                continue;
            }
            rect.top = v.chrome.profile.frame_top(d);
            v.layout(rect, false);
        }
        if live {
            if let Some(v) = self.items.get_mut(self.selected) {
                rect.top = v.chrome.profile.frame_top(d);
                if release && self.page == 0 {
                    v.release_size(rect);
                } else {
                    v.layout(rect, true);
                }
            }
        }
        if panel {
            self.position_surface();
        }
        self.arm_badges();
        if focus && self.page == 0 {
            if let Some(v) = self.items.get(self.selected) {
                v.activate()
            }
        }
        self.refresh()
    }
    unsafe fn refresh(&self) {
        self.update_title();
        InvalidateRect(self.h, null(), 0);
    }
    unsafe fn update_title(&self) {
        let n = self.items.iter().filter(|i| i.unread > 0).count();
        let title = if n == 0 {
            TITLE.into()
        } else {
            format!("Strata · {n} 个窗口有未读消息")
        };
        let mut current = [0u16; 96];
        let len = GetWindowTextW(self.h, current.as_mut_ptr(), 96);
        if !title
            .encode_utf16()
            .eq(current[..len as usize].iter().copied())
        {
            SetWindowTextW(self.h, w(&title).as_ptr());
        }
    }
    unsafe fn reload(&mut self) {
        self.replace_list(scan(self.all));
        self.offset = 0;
    }
    unsafe fn replace_list(&mut self, next: Vec<Candidate>) {
        self.extra.panel_press = None;
        self.list = next;
        self.extra
            .failed
            .retain(|id, _| self.list.iter().any(|c| c.identity() == *id));
        self.extra.elevated = self
            .list
            .iter()
            .filter(|v| elevation::requires_admin(v))
            .map(Candidate::identity)
            .collect();
    }
    // EnumWindows returns z-order. Preserve the order of existing accounts
    // within a platform so merely switching applications cannot move a row.
    unsafe fn refresh_candidates(&mut self, mut next: Vec<Candidate>) {
        next.sort_by_key(|v| {
            (
                v.kind,
                self.list
                    .iter()
                    .position(|old| old.identity() == v.identity())
                    .unwrap_or(usize::MAX),
            )
        });
        if self
            .list
            .iter()
            .map(|v| (v.identity(), v.kind, &v.name))
            .eq(next.iter().map(|v| (v.identity(), v.kind, &v.name)))
        {
            return;
        }
        self.replace_list(next);
        // A live scan can change the height of the management sheet
        // without producing a WM_SIZE on the main window.
        if matches!(self.page, 1 | 3) {
            self.position_surface();
        }
        self.hits.clear();
        self.hover = None;
        if matches!(
            self.extra.focus,
            Some(Action::Attach(_) | Action::Locate(_))
        ) {
            self.extra.focus = None;
        }
        self.refresh();
    }
    unsafe fn remove_item(&mut self, i: usize) {
        self.hide_tip();
        if let Some(item) = self.items.get_mut(i) {
            self.extra.icons_state.release(item.c.pid);
            if !item.restore() {
                self.page = 1;
                self.status = if item.resizing() {
                    "客户端仍在调整窗口，请稍后再试"
                } else {
                    "无法弹出窗口，请稍后重新尝试"
                }
                .into();
                return;
            }
            if matches!(self.page, 4 | 5) {
                if self.extra.index == i {
                    self.page = 0;
                    self.extra.record = false;
                } else if self.extra.index > i {
                    self.extra.index -= 1
                }
            }
            self.items.remove(i);
            self.cancel_route();
            self.hits.clear();
            let key = self.extra.keys.remove(i);
            self.release_key(&key);
            if key.starts_with('~') {
                if let Some(o) = self.cfg["notes"].as_object_mut() {
                    o.remove(&key);
                }
            }
            self.cancel_drag();
            self.extra.focus = None;
            if self.selected > i {
                self.selected -= 1
            }
            self.selected = self.selected.min(self.items.len().saturating_sub(1));
            if self.items.is_empty() {
                self.page = 0
            }
        }
    }
    unsafe fn after_remove(&mut self) {
        if self.items.is_empty() {
            self.extra.filter = false;
            self.scroll = 0;
        }
        self.reload();
        if self.tray {
            self.alerts(false);
        }
    }
    unsafe fn detach(&mut self, i: usize) {
        self.remove_item(i);
        self.after_remove();
    }
    unsafe fn prune(&mut self) {
        let count = self.items.len();
        for i in (0..count).rev() {
            let v = &self.items[i];
            if !v.c.valid() || GetParent(v.c.h) != v.frame {
                self.remove_item(i);
            }
        }
        if self.items.len() != count {
            self.after_remove();
            self.sync_extra();
            self.layout(false);
        }
    }
    unsafe fn restore_all(&mut self) -> bool {
        for i in (0..self.items.len()).rev() {
            self.remove_item(i)
        }
        self.after_remove();
        self.items.is_empty()
    }
    unsafe fn choose(&mut self, c: Candidate) {
        let identity = c.identity();
        match Hosted::attach(self.h, c) {
            Ok(mut v) => {
                self.extra.failed.remove(&identity);
                self.extra.elevated.remove(&identity);
                self.hide_tip();
                self.scroll = self.items.len();
                self.selected = self.items.len();
                if self.extra.retry_launch == Some(v.c.kind) {
                    self.extra.retry_launch = None;
                }
                let key = self.start_identity(&mut v);
                self.extra.keys.push(key.clone());
                self.items.push(v);
                self.assign_number(self.selected);
                self.extra.wait = None;
                self.extra.wake_request = None;
                self.extra.filter = false;
                self.page = 0;
                self.status.clear();
                self.bind(&key, shortcuts::code(&self.cfg["notes"][&key]["key"]));
                self.recheck_slots(self.items[self.selected].c.kind);
                self.apply_order();
                // Start after the attach batch and layout finish, without
                // waiting behind the first WM_PAINT for a low-priority timer.
                if self.on("badge") {
                    let mut next = zeroed();
                    if PeekMessageW(&mut next, self.h, FIRST_SAMPLE, FIRST_SAMPLE, PM_NOREMOVE) == 0
                    {
                        PostMessageW(self.h, FIRST_SAMPLE, 0, 0);
                    }
                }
            }
            Err(e) => {
                self.extra.failed.insert(identity, e.clone());
                self.status = e;
            }
        }
    }
    unsafe fn launch(&mut self, kind: usize) {
        if !supported(kind) {
            return;
        }
        self.extra.retry_launch = None;
        self.extra.wait = None;
        self.extra.wake_request = None;
        if GetKeyState(VK_SHIFT as i32) >= 0 && self.use_existing(kind) {
            return;
        }
        let known = PathBuf::from(&self.extra.paths[kind]);
        if GetKeyState(VK_SHIFT as i32) >= 0 && known.is_file() && launch::supports(kind, &known) {
            self.start_app(kind, known);
            return;
        }
        let mut buf = [0u16; 1024];
        let initial = w(&self.extra.paths[kind]);
        if initial.len() < 1024 {
            buf[..initial.len()].copy_from_slice(&initial);
        }
        let filter = w("聊天客户端\0*.exe\0");
        let title = w("选择微信、企业微信或钉钉主程序");
        let mut of: OPENFILENAMEW = zeroed();
        of.lStructSize = size_of::<OPENFILENAMEW>() as _;
        of.hwndOwner = self.h;
        of.lpstrFilter = filter.as_ptr();
        of.lpstrTitle = title.as_ptr();
        of.lpstrFile = buf.as_mut_ptr();
        of.nMaxFile = 1024;
        of.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR;
        if GetOpenFileNameW(&mut of) == 0 {
            return;
        }
        let path = PathBuf::from(String::from_utf16_lossy(
            &buf[..buf.iter().position(|v| *v == 0).unwrap_or(0)],
        ));
        self.start_app(kind, path)
    }
    unsafe fn register(&mut self) {
        self.bind("", shortcuts::code(&self.cfg["hotkey"]));
    }
    unsafe fn show(&mut self) {
        self.end_capture();
        ShowWindow(
            self.h,
            if IsIconic(self.h) != 0 {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        SetForegroundWindow(self.h);
    }
    unsafe fn action(&mut self, a: Action) {
        self.extra.panel_press = None;
        let a = if a == Action::Dismiss {
            Action::Back
        } else {
            a
        };
        self.cancel_route();
        self.extra.wx_recovery = None;
        if a == Action::Inert {
            return;
        }
        self.status.clear();

        self.extra.record = false;
        if self.page == 2 && (self.stage_preference(a) || !self.leave_preferences(a)) {
            self.extra.focus = None;
            self.refresh();
            return;
        }
        let a = if a == Action::SaveSettings {
            Action::Back
        } else {
            a
        };
        if self.extra.slide.is_some() && a != Action::Collapse {
            self.layout(false);
        }
        match a {
            Action::Bulk => {
                let targets: Vec<_> = self
                    .list
                    .iter()
                    .filter(|c| supported(c.kind))
                    .cloned()
                    .collect();
                if self.manual_admin(&targets) {
                    return;
                }
                self.bulk()
            }
            Action::Manage => {
                self.page = 1;
                self.reload()
            }
            Action::Settings => {
                self.extra.pending_settings.clear();
                self.page = 2;
                self.extra.settings_scroll = 0;
                self.extra.tab = 0
            }
            Action::Back => {
                self.extra.wait = None;
                self.extra.wake_request = None;
                self.page = 0;
                if self.all {
                    self.all = false;
                    self.reload();
                }
            }
            Action::All => {
                self.all = !self.all;
                self.reload()
            }
            Action::Refresh => {
                self.reload();
                self.status = if self.list.is_empty() {
                    "未发现新的独立窗口".into()
                } else {
                    format!("已刷新，共 {} 个窗口", self.list.len())
                }
            }
            Action::CancelLaunch => {
                self.extra.retry_launch = None;
                self.extra.wait = None;
                self.extra.wake_request = None;
                self.status = "已取消等待，客户端保持独立".into();
            }
            Action::Launch => {
                self.all = false;
                self.page = 3;
                self.reload()
            }
            Action::Locate(i) => {
                if let Some(c) = self.list.get(i) {
                    if c.valid() {
                        if IsIconic(c.h) != 0 {
                            ShowWindowAsync(c.h, SW_RESTORE);
                        }
                        if SetForegroundWindow(c.h) != 0 {
                            return;
                        }
                        self.status = "无法切换到该窗口，请从任务栏打开后重试".into();
                    } else {
                        self.reload();
                        self.status = "窗口已关闭或变化，已重新查找".into();
                    }
                }
            }
            Action::Attach(i) => {
                if let Some(c) = self.list.get(i).cloned() {
                    if self.manual_admin(std::slice::from_ref(&c)) {
                        return;
                    }
                    self.choose(c)
                }
            }
            Action::Select(i) => {
                if i < self.items.len() {
                    if self.extra.filter {
                        self.scroll = i
                    }
                    self.selected = i;
                    self.page = 0;
                    self.extra.filter = false
                }
            }
            Action::Detach(i) => {
                if self.page == 4 {
                    self.page = 0
                }
                self.detach(i)
            }
            Action::Restore => {
                self.restore_all();
            }
            Action::Tray => {
                self.end_capture();
                self.remember();
                if let Some(v) = self.items.get(self.selected) {
                    v.activate_app(false)
                }
                self.cancel_drag();
                self.hide_tip();
                if self.tray {
                    ShowWindow(self.h, SW_HIDE);
                } else {
                    ShowWindow(self.h, SW_MINIMIZE);
                }
                self.layout(false);
                return;
            }
            Action::Quit => {
                if (self.page == 2 || !self.items.is_empty())
                    && MessageBoxW(
                        self.h,
                        w(if self.items.is_empty() {
                            "将退出 Strata。"
                        } else {
                            "将恢复所有客户端的独立窗口并退出 Strata。"
                        })
                        .as_ptr(),
                        w("确认退出？").as_ptr(),
                        MB_OKCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2,
                    ) != IDOK
                {
                    return;
                }
                self.remember();
                if self.restore_all() {
                    self.notify(NIM_DELETE);
                    self.release_key("");
                    DestroyWindow(self.h);
                    return;
                }
                MessageBoxW(
                    self.h,
                    w(&self.status).as_ptr(),
                    w(TITLE).as_ptr(),
                    MB_ICONWARNING,
                );
            }
            Action::Theme(v) => {
                self.cfg["theme"] = json!(v);
                self.save()
            }
            Action::Auto => self.toggle("auto"),
            Action::Collapse => return self.toggle_sidebar(),
            Action::HideClose => self.toggle("hide"),
            Action::CombineTray => {
                self.toggle("combine_tray");
                self.sync_tray_icons(true);
            }
            Action::Unread => {
                self.toggle("badge");
                self.reset_alerts();
            }
            Action::Hotkey => {
                self.extra.record = true;
                SetFocus(self.h);
            }
            Action::ClearKey => self.record_key(0),
            // Startup is available only through the staged settings page.
            Action::Startup => (),
            Action::Prev => self.offset = self.offset.saturating_sub(1),
            Action::Next => {
                if self.offset + 1 < self.list.len() + self.items.len() {
                    self.offset += 1
                }
            }
            other => self.other(other),
        }
        if IsWindow(self.h) == 0 {
            return;
        }
        if self.page != 0 && self.page != 5 && GetForegroundWindow() == self.h {
            SetFocus(self.h);
        }
        self.sync_extra();
        self.extra.focus = None;
        self.hits.clear();
        self.hover = None;
        self.layout(matches!(
            a,
            Action::Select(_)
                | Action::Attach(_)
                | Action::Platform(_)
                | Action::Back
                | Action::Bulk
                | Action::SaveNote
                | Action::Pin(_)
                | Action::Detach(_)
                | Action::Restore
        ))
    }
    fn tray_image(&self) -> HICON {
        if self.extra.alerts.lit && !self.extra.alerts.mark.is_null() {
            self.extra.alerts.mark
        } else {
            self.icon
        }
    }
    // Keep tooltip text, routing, and hover state stable during a blink.
    unsafe fn notify_icon_only(&self) {
        let mut n: NOTIFYICONDATAW = zeroed();
        n.cbSize = size_of::<NOTIFYICONDATAW>() as _;
        n.hWnd = self.h;
        n.uID = 1;
        n.uFlags = NIF_ICON;
        n.hIcon = self.tray_image();
        Shell_NotifyIconW(NIM_MODIFY, &n);
    }
    unsafe fn notify(&self, cmd: u32) -> bool {
        let mut n: NOTIFYICONDATAW = zeroed();
        n.cbSize = size_of::<NOTIFYICONDATAW>() as _;
        n.hWnd = self.h;
        n.uID = 1;
        n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        n.uCallbackMessage = TRAY;
        n.hIcon = self.tray_image();
        let rows = self.unread_order();
        if self.extra.native_tip || rows.is_empty() {
            n.uFlags |= NIF_SHOWTIP;
        }
        let tip = self.unread_list(&rows);
        let mut used = 0;
        for c in tip.chars() {
            if used + c.len_utf16() >= n.szTip.len() {
                break;
            }
            let mut buf = [0; 2];
            for &unit in c.encode_utf16(&mut buf).iter() {
                n.szTip[used] = unit;
                used += 1;
            }
        }
        let ok = Shell_NotifyIconW(cmd, &n) != 0;
        if ok && cmd == NIM_ADD {
            n.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &n);
        }
        ok
    }
    unsafe fn tick(&mut self) {
        self.periodic();
        let showing_list = matches!(self.page, 1 | 3) || self.items.is_empty() && self.page == 0;
        if showing_list
            && IsWindowVisible(self.h) != 0
            && IsIconic(self.h) == 0
            && self.extra.drag.is_none()
            && GetKeyState(VK_LBUTTON as i32) >= 0
            && self.extra.wait.is_none()
        {
            self.refresh_candidates(scan(self.all));
        }
        // A native WeCom panel has already enlarged its child. Let the
        // queued WM_SIZE update the frame before enforcing its new bounds.
        if !self.fit_panel() {
            self.align_clients(None);
        }
        self.poll_clients();
        self.verify_badge_surface();
        self.sync_tray_icons(false);
    }
    unsafe fn popup(&mut self) {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(menu, MF_STRING, 1, w("恢复窗口").as_ptr());
        let unread = self.unread_order();
        if !unread.is_empty() {
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING | MF_DISABLED, 0, w("未读消息").as_ptr());
        }
        for i in unread.iter().copied() {
            let text = format!(
                "{}    {}",
                self.account(i).replace('&', "&&"),
                self.amount(i)
            );
            AppendMenuW(menu, MF_STRING, 0x4000 + i, w(&text).as_ptr());
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        let accounts = CreatePopupMenu();
        for (i, v) in self.items.iter().enumerate() {
            let mut label = self.account(i).replace('&', "&&");
            if v.unread > 0 && v.watch.stale.is_none() {
                label.push_str(&format!("  ({})", self.amount(i)));
            }
            let flags = if i == self.selected && self.page == 0 {
                MF_CHECKED
            } else {
                0
            };
            AppendMenuW(accounts, MF_STRING | flags, 100 + i, w(&label).as_ptr());
        }
        if !self.items.is_empty() {
            AppendMenuW(menu, MF_POPUP, accounts as _, w("切换账号").as_ptr());
        } else {
            DestroyMenu(accounts);
        }
        let themes = CreatePopupMenu();
        for (k, t) in ["跟随系统", "浅色", "深色"].iter().enumerate() {
            let checked = if theme::mode(&self.cfg["theme"]) as usize == k {
                MF_CHECKED
            } else {
                0
            };
            AppendMenuW(themes, MF_STRING | checked, 10 + k, w(t).as_ptr());
        }
        AppendMenuW(menu, MF_POPUP, themes as _, w("主题").as_ptr());
        for (i, s) in ["窗口管理", "恢复所有窗口", "退出并恢复所有窗口"]
            .iter()
            .enumerate()
        {
            if i == 2 {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
            }
            AppendMenuW(
                menu,
                MF_STRING
                    | if i == 1 && self.items.is_empty() {
                        MF_GRAYED
                    } else {
                        0
                    },
                i + 2,
                w(s).as_ptr(),
            );
        }
        let mut p = zeroed();
        GetCursorPos(&mut p);
        SetForegroundWindow(self.h);
        let n = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            p.x,
            p.y,
            0,
            self.h,
            null(),
        );
        DestroyMenu(menu);
        PostMessageW(self.h, WM_NULL, 0, 0);
        match n {
            10..=12 => self.action(Action::Theme((n - 10) as u8)),
            id if id >= 0x4000 => self.unread_target((id - 0x4000) as usize),
            id if id >= 100 => {
                self.show();
                self.scroll = (id - 100) as usize;
                self.action(Action::Select(self.scroll))
            }
            1 => {
                self.show();
                self.layout(true)
            }
            2 => {
                self.show();
                self.action(Action::Manage)
            }
            3 => self.action(Action::Restore),
            4 => self.action(Action::Quit),
            _ => (),
        }
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    if msg >= 0xc000 {
        let (taskbar, button) = shell_messages();
        if msg == taskbar || msg == button {
            PostMessageW(h, SHELL_CHANGE, msg as _, 0);
            return 0;
        }
    }
    match msg {
        TRAY | WM_HOTKEY => {
            // The outer loop consumes these messages. Synchronous deliveries
            // have to be converted into queued messages first.
            PostMessageW(h, if msg == TRAY { TRAY_RELAY } else { KEY_RELAY }, a, b);
            0
        }
        WM_COMMAND if a & 0xffff == NOTE_FIELD && a >> 16 == EN_CHANGE as usize => {
            // Do not use the incoming HWND or read keystrokes. Paint reads
            // only our own edit control, without committing the draft.
            InvalidateRect(h, null(), 0);
            0
        }
        WM_CTLCOLOREDIT => {
            let theme = GetPropW(b as _, w("FW.Theme").as_ptr()) as usize;
            if theme == 0 {
                return DefWindowProcW(h, msg, a, b);
            }
            let bg = if theme == 1 { 0x2e2b26 } else { 0xf8f7f4 };
            SetTextColor(a as _, if theme == 1 { 0xf6f6f2 } else { 0x292617 });
            SetBkColor(a as _, bg);
            SetDCBrushColor(a as _, bg);
            GetStockObject(DC_BRUSH) as _
        }
        WM_ACTIVATEAPP => {
            UnregisterHotKey(h, 2);
            PostMessageW(h, EVENT, WM_ACTIVATEAPP as _, a as _);
            0
        }
        WM_ENDSESSION if a != 0 => {
            PostMessageW(h, EVENT, WM_ENDSESSION as _, 0);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        WM_GETMINMAXINFO => {
            placement::limit(h, &mut *(b as *mut MINMAXINFO));
            0
        }
        WM_DPICHANGED => {
            // A native snap/move loop can consume the posted EVENT, and
            // starting a second drag resets Motion::changed. Keep the DPI
            // transition on this HWND until the outer loop has settled it.
            SetPropW(h, placement::DPI_PENDING, 1usize as _);
            let r = *(b as *const RECT);
            SetWindowPos(
                h,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                // Pixels at the previous scale cannot be reused. Avoid
                // copying the full foreign client during the DPI callback.
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS | SWP_DEFERERASE,
            );
            PostMessageW(h, EVENT, msg as _, 0);
            0
        }
        WM_CREATE => {
            placement::configure_outline(h);
            0
        }
        WM_NCCALCSIZE => 0,
        // The client area covers the entire HWND. Never let the default
        // non-client painter draw its thick active/inactive frame on top.
        WM_NCPAINT => 0,
        WM_NCACTIVATE => DefWindowProcW(h, msg, a, -1),
        WM_NCHITTEST => {
            let mut pt = POINT {
                x: b as i16 as i32,
                y: (b >> 16) as i16 as i32,
            };
            ScreenToClient(h, &mut pt);
            let mut r = zeroed();
            GetClientRect(h, &mut r);
            let z = 5 * GetDpiForWindow(h) as i32 / 96;
            let corner = z * 3;
            if IsZoomed(h) == 0 {
                match (
                    pt.x < corner,
                    pt.x >= r.right - corner,
                    pt.y < corner,
                    pt.y >= r.bottom - corner,
                ) {
                    (true, _, true, _) => return HTTOPLEFT as _,
                    (_, true, true, _) if pt.x >= r.right - 2 * z || pt.y < z => {
                        return HTTOPRIGHT as _
                    }
                    (true, _, _, true) => return HTBOTTOMLEFT as _,
                    (_, true, _, true) => return HTBOTTOMRIGHT as _,
                    _ => {}
                }
                let edge = match (
                    pt.x < z,
                    pt.x >= r.right - z,
                    pt.y < z,
                    pt.y >= r.bottom - z,
                ) {
                    (true, _, true, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, _, _, _) => HTLEFT,
                    (_, true, _, _) => HTRIGHT,
                    (_, _, true, _) => HTTOP,
                    (_, _, _, true) => HTBOTTOM,
                    _ => HTCLIENT,
                };
                if edge != HTCLIENT {
                    return edge as _;
                }
            }
            let d = placement::layout_scale(h);
            let side = GetPropW(h, windows_sys::core::w!("Strata.RailDips")) as usize as i32;
            let title =
                chrome::Title::window(h, chrome::Profile::current(h), r.right - side * d / 96, d);
            if caption::header(pt.x, pt.y, side, d, title)
                && GetPropW(h, windows_sys::core::w!("FW.Modal")).is_null()
            {
                HTCAPTION as _
            } else {
                HTCLIENT as _
            }
        }
        WM_WINDOWPOSCHANGING if b != 0 => {
            let rc = DefWindowProcW(h, msg, a, b);
            let pos = &mut *(b as *mut WINDOWPOS);
            if pos.flags & (SWP_NOSIZE | SWP_HIDEWINDOW | SWP_SHOWWINDOW) == 0 {
                desktop::resize(h, |app| {
                    if app.extra.motion.active && app.page == 0 && !app.items.is_empty() {
                        pos.flags |= SWP_DEFERERASE;
                    }
                });
            }
            rc
        }
        WM_ENTERSIZEMOVE => {
            desktop::resize(h, |app| app.extra.motion.begin());
            0
        }
        WM_MOVING => {
            // The shell takes over at a screen edge. Do not use the cursor
            // for WM_SIZING or for programmatic window placement.
            desktop::resize(h, |app| {
                let mut cursor = POINT { x: 0, y: 0 };
                if app.extra.motion.active && GetCursorPos(&mut cursor) != 0 {
                    app.extra.motion.drop_point = Some(cursor);
                }
            });
            DefWindowProcW(h, msg, a, b)
        }
        WM_PARENTNOTIFY if a as u16 == WM_LBUTTONDOWN as u16 => {
            // A conversation or toolbar change may move the title controls.
            // Do not retain or relay the actual click coordinates.
            PostMessageW(h, WORK_TITLE, 0, 0);
            DefWindowProcW(h, msg, a, b)
        }
        WM_TIMER if a == motion::RESIZE_TIMER => {
            KillTimer(h, motion::RESIZE_TIMER);
            desktop::resize(h, |app| app.finish_pending_size());
            0
        }
        WM_EXITSIZEMOVE => {
            KillTimer(h, motion::RESIZE_TIMER);
            let mut resized = true;
            desktop::resize(h, |app| {
                resized = app.extra.motion.changed;
                app.extra.motion.end();
            });
            PostMessageW(h, EVENT, msg as _, resized as _);
            0
        }
        WM_SIZE => {
            // motion_size invalidates only the exposed bands. Both the
            // custom drag loop and the system move loop dispatch WM_PAINT.
            // A synchronous redraw here blocks the next pointer sample and
            // presents obsolete sizes while a client is still reflowing.
            if !desktop::resize(h, |app| app.motion_size()) {
                PostMessageW(h, EVENT, msg as _, b);
            }
            0
        }
        WM_SETTINGCHANGE
        | WM_THEMECHANGED
        | WM_SYSCOLORCHANGE
        | WM_DWMCOMPOSITIONCHANGED
        | WM_FONTCHANGE => {
            // WM_SETTINGCHANGE's string is valid only for this dispatch.
            PostMessageW(h, EVENT, msg as _, 0);
            DefWindowProcW(h, msg, a, b)
        }
        WM_CLOSE | WM_SHOWWINDOW | WM_DISPLAYCHANGE => {
            PostMessageW(h, EVENT, msg as _, b);
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = zeroed();
            let dc = BeginPaint(h, &mut ps);
            let mut blit = false;
            let in_loop = desktop::resize(h, |app| blit = app.paint_motion(dc, ps.rcPaint));
            EndPaint(h, &ps);
            if !blit && (!in_loop || !desktop::resize(h, |app| app.paint())) {
                let mut pending = zeroed();
                if PeekMessageW(&mut pending, h, DRAW, DRAW, PM_NOREMOVE) == 0 {
                    PostMessageW(h, DRAW, 0, 0);
                }
            }
            0
        }
        _ => DefWindowProcW(h, msg, a, b),
    }
}
fn main() -> std::process::ExitCode {
    unsafe {
        SetCurrentProcessExplicitAppUserModelID(w("Strata.Desktop").as_ptr());
        let _com = notify::Apartment::enter();
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetThreadDpiHostingBehavior(DPI_HOSTING_BEHAVIOR_MIXED);
        if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--self-test")) {
            return std::process::ExitCode::from(diagnostic::run() as u8);
        }
        run();
    }
    std::process::ExitCode::SUCCESS
}
unsafe fn run() {
    shell_messages();
    let resume = match elevation::receive() {
        Ok(Some(s)) => Some(s),
        Ok(None) => match restart::Session::receive() {
            Ok(s) => s,
            Err(_) => return,
        },
        Err(_) => return,
    };
    let class = w(CLASS);
    let Some(_instance) = desktop::Instance::enter(&class) else {
        return;
    };
    let module = GetModuleHandleW(null());
    let icon = ui::icon();
    let wc = WNDCLASSW {
        style: CS_DBLCLKS,
        lpfnWndProc: Some(proc),
        hInstance: module,
        hIcon: icon,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: class.as_ptr(),
        ..zeroed()
    };
    RegisterClassW(&wc);
    let mut area: RECT = zeroed();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut area as *mut _ as _, 0);
    let d = GetDpiForSystem() as i32;
    let (cfg, path) = settings();
    let pos = placement::Bounds::from_cfg(&cfg, area, d);
    let h = CreateWindowExW(
        0,
        class.as_ptr(),
        w(TITLE).as_ptr(),
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        pos.x,
        pos.y,
        pos.width,
        pos.height,
        null_mut(),
        null_mut(),
        module,
        null(),
    );
    if h.is_null() {
        return;
    }
    windows_sys::Win32::UI::Input::Ime::ImmAssociateContext(h, null_mut());
    let mut app = Box::new(App::new(h, icon, cfg, path));
    app.find_apps();
    app.tray = app.notify(NIM_ADD);
    app.register();
    app.reload();
    ShowWindow(h, if pos.max { SW_SHOWMAXIMIZED } else { SW_SHOW });
    if let Some(state) = resume {
        state.recover(&mut app)
    } else if app.on("auto")
        || std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--attach-running"))
    {
        app.bulk();
        app.layout(true)
    }
    app.sync_extra();
    app.periodic();
    app.layout(false);
    SetTimer(h, 1, 1800, None);
    SetTimer(h, 2, 100, None);
    let mut app = dispatch_messages(app, |_| true);
    app.cleanup();
    DestroyIcon(icon);
}

// The diagnostic uses the same message loop, with a queue boundary between
// its input sequences. Normal operation runs until Windows sends WM_QUIT.
unsafe fn dispatch_messages(mut app: Box<App>, mut consume: impl FnMut(&MSG) -> bool) -> Box<App> {
    let h = app.h;
    let (taskbar, button) = shell_messages();
    let mut msg: MSG = zeroed();
    let mut caption = caption::Caption::default();
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 && consume(&msg) {
        app.route_header(&mut msg);
        if app.extra.slide.is_some()
            && msg.hwnd == h
            && matches!(
                msg.message,
                WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK | WM_SYSCOMMAND | WM_MOUSEWHEEL
            )
        {
            app.layout(false);
            app.paint();
        }
        let mut route = caption::Route::Normal;
        if caption.active() {
            app = desktop::during(app, || {
                route = caption.track(h, &msg);
            });
        } else if caption.begin(&mut app, &msg) {
            continue;
        }
        match route {
            caption::Route::Normal => {}
            caption::Route::Handled => continue,
            caption::Route::Native(point) => {
                app = desktop::during(app, || {
                    DefWindowProcW(h, WM_NCLBUTTONDOWN, HTCAPTION as _, point);
                });
                app.finish_native_move();
                continue;
            }
        }
        if msg.message == WM_MOUSEMOVE
            && (msg.hwnd == h
                || msg.hwnd == app.extra.surface.sheet
                || msg.hwnd == app.extra.surface.shade)
        {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as _,
                dwFlags: TME_LEAVE,
                hwndTrack: msg.hwnd,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut track);
        }
        app.extra.surface.input(h, &mut msg);
        let m = match msg.message {
            TRAY_RELAY => TRAY,
            KEY_RELAY => WM_HOTKEY,
            other => other,
        };
        let a = msg.wParam;
        let b = msg.lParam;
        if app.fly_click(&msg) || app.keys(&msg) {
            continue;
        }
        if msg.hwnd == h {
            match m {
                EVENT => {
                    match a as u32 {
                        WM_ACTIVATEAPP => {
                            if b == 0 {
                                app.cancel_route();
                            }
                            app.extra.guard = false;
                            if let Some(v) = app.items.get(app.selected) {
                                if app.page == 0 {
                                    v.activate_app(b != 0)
                                }
                            }
                            if let Some(v) = app.items.get_mut(app.selected) {
                                v.chrome.retry();
                            }
                            app.refresh();
                        }
                        WM_ENDSESSION => {
                            app.stop_sidebar();
                            app.remember();
                            app.settle_rail(true);
                            app.restore_all();
                            app.notify(NIM_DELETE);
                        }
                        WM_CLOSE => app.action(if app.page != 0 {
                            Action::Back
                        } else if app.on("hide") && app.tray {
                            Action::Tray
                        } else {
                            Action::Quit
                        }),
                        WM_SIZE => {
                            if IsIconic(h) != 0 {
                                app.cancel_route();
                            }
                            app.sync_extra();
                            app.layout(false)
                        }
                        WM_SHOWWINDOW => app.layout(false),
                        WM_DPICHANGED => {
                            app.extra.text_cache.release();
                            app.settle_display();
                        }
                        WM_EXITSIZEMOVE => {
                            if !app.extra.motion.active {
                                if !app.settle_display() {
                                    if b != 0 || app.frame_outdated() {
                                        app.sync_extra();
                                        app.place_windows(false, true);
                                    } else if let Some(client) = app.items.get(app.selected) {
                                        client.anchor();
                                    }
                                }
                                app.poll_clients();
                                app.remember();
                            }
                        }
                        WM_DISPLAYCHANGE => {
                            app.hide_tip();
                            app.alerts(true);
                            if IsIconic(h) == 0 && IsZoomed(h) == 0 {
                                let mut area: RECT = zeroed();
                                SystemParametersInfoW(
                                    SPI_GETWORKAREA,
                                    0,
                                    &mut area as *mut _ as _,
                                    0,
                                );
                                let pos = placement::Bounds::from_cfg(
                                    &app.cfg,
                                    area,
                                    GetDpiForSystem().max(96) as i32,
                                );
                                SetWindowPos(
                                    h,
                                    null_mut(),
                                    pos.x,
                                    pos.y,
                                    pos.width,
                                    pos.height,
                                    SWP_NOZORDER | SWP_NOACTIVATE,
                                );
                            }
                            app.layout(false)
                        }
                        WM_SETTINGCHANGE
                        | WM_FONTCHANGE
                        | WM_THEMECHANGED
                        | WM_SYSCOLORCHANGE
                        | WM_DWMCOMPOSITIONCHANGED => {
                            placement::configure_outline(h);
                            app.extra.text_cache.release();
                            app.refresh_windows_theme();
                            app.sync_extra();
                            app.refresh()
                        }
                        _ => {
                            app.sync_extra();
                            app.refresh()
                        }
                    }
                    continue;
                }
                DRAW_RAIL => {
                    app.paint_badges();
                    continue;
                }
                DRAW => {
                    app.alerts(false);
                    if IsWindowVisible(app.h) != 0 && IsIconic(app.h) == 0 {
                        app.paint();
                    } else {
                        app.release_hidden_surfaces();
                    }
                    continue;
                }
                FLY_DRAW => {
                    app.paint_fly();
                    continue;
                }
                WM_TIMER if a == sidebar::TIMER => {
                    app.sidebar_tick(std::time::Instant::now());
                    continue;
                }
                WM_TIMER if a == 1 => {
                    app.refresh_windows_theme();
                    app.tick();
                    continue;
                }
                FIRST_SAMPLE | WM_TIMER if msg.message == FIRST_SAMPLE || a == 3 => {
                    app.poll_due();
                    continue;
                }
                WM_TIMER if a == 2 => {
                    app.settle_rail(false);
                    if app.extra.wait.is_some() {
                        app.periodic();
                    }
                    app.pump_updates();
                    if IsWindow(h) == 0 {
                        continue;
                    }
                    app.prune();
                    app.watch_presence();
                    app.settle_display();
                    app.service_client_frame();
                    if std::mem::take(&mut app.extra.verify_badges) {
                        app.verify_badge_surface();
                    }
                    if app.refresh_title() {
                        app.refresh();
                    }
                    app.guard();
                    app.pulse();
                    app.fly_timer();
                    app.drag_scroll();
                    if app.extra.change_order {
                        app.poll_clients();
                    }
                    continue;
                }
                WM_HOTKEY if a == 2 => {
                    app.hide_tip();
                    continue;
                }
                WM_HOTKEY => {
                    app.summon(a);
                    continue;
                }
                TRAY => {
                    let v4 = b as u32 >> 16 == 1;
                    match b as u32 & 0xffff {
                        WM_MOUSEMOVE | NIN_POPUPOPEN => app.tray_hover(),
                        NIN_SELECT | 1025 => app.tray_click(),
                        WM_LBUTTONUP if !v4 => app.tray_click(),
                        WM_RBUTTONUP | WM_CONTEXTMENU
                            if !v4 || b as u32 & 0xffff == WM_CONTEXTMENU =>
                        {
                            app.hide_tip();
                            app.popup()
                        }
                        _ => (),
                    }
                    continue;
                }
                CLIENT_GONE => {
                    // Ignore queued notices from detached windows. Revalidate the
                    // live HWND, PID and parent before releasing any bindings.
                    if app.items.iter().any(|v| v.watches(a, b as HWND)) {
                        app.prune();
                    }
                    continue;
                }
                WORK_TITLE => {
                    app.refresh_work_title();
                    continue;
                }
                ALIGN_CLIENT => {
                    app.align_clients(Some((a, b as HWND)));
                    continue;
                }
                COMPANION => {
                    app.badge_event(COMPANION, a, b as _);
                    for v in &mut app.items {
                        v.new_companion(a, b as _);
                    }
                    continue;
                }
                DIRTY_BADGE | CLIENT_NOTICE => {
                    app.badge_event(m, a, b as _);
                    continue;
                }
                BADGE => {
                    app.poll_clients();
                    continue;
                }
                WM_MOUSEWHEEL if app.page == 2 => {
                    let delta = (a >> 16) as i16;
                    app.scroll_preferences(-i32::from(delta.signum()) * 56);
                    continue;
                }
                WM_MOUSEWHEEL if app.page == 0 => {
                    if (a >> 16) as i16 > 0 {
                        app.scroll = app.scroll.saturating_sub(1)
                    } else {
                        app.scroll = app.scroll.saturating_add(1)
                    }
                    app.refresh();
                    continue;
                }
                WM_MOUSEWHEEL if matches!(app.page, 1 | 3) => {
                    let mut pt = msg.pt;
                    ScreenToClient(h, &mut pt);
                    if !app.panel_contains(pt) {
                        continue;
                    }
                    app.action(if (a >> 16) as i16 > 0 {
                        Action::Prev
                    } else {
                        Action::Next
                    });
                    continue;
                }
                WM_MOUSEMOVE | WM_LBUTTONUP | WM_RBUTTONUP | WM_LBUTTONDOWN => {
                    let p = POINT {
                        x: b as i16 as i32,
                        y: (b >> 16) as i16 as i32,
                    };
                    let over = app
                        .hits
                        .iter()
                        .rev()
                        .find(|(r, _)| PtInRect(r, p) != 0)
                        .map(|(_, a)| *a)
                        .or_else(|| {
                            (app.page != 0 && !app.hits.is_empty() && !app.panel_contains(p))
                                .then_some(Action::Dismiss)
                        });
                    if app.drag_message(m, over, p) {
                        continue;
                    }
                    if app.page != 0 && !app.panel_pointer(m, over) {
                        continue;
                    }
                    app.set_hover(over);
                    if !matches!(over, None | Some(Action::Inert | Action::Dismiss)) {
                        SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                    }
                    if m == WM_RBUTTONUP {
                        if let Some(Action::Select(i)) = over {
                            app.extra.menu = (p.x * 96 / app.dpi(), p.y * 96 / app.dpi());
                            app.action(Action::Menu(i))
                        }
                    }
                    if m == WM_LBUTTONUP {
                        if let Some(act) = over {
                            app.action(act)
                        }
                    }
                    continue;
                }
                WM_MOUSELEAVE => {
                    app.set_hover(None);
                    continue;
                }
                WM_KEYDOWN
                    if a == VK_F5 as usize
                        && (matches!(app.page, 1 | 3) || app.page == 0 && app.items.is_empty()) =>
                {
                    app.action(Action::Refresh);
                    continue;
                }
                _ if button != 0 && (m == button || m == SHELL_CHANGE && a == button as usize) => {
                    app.alerts(true);
                    continue;
                }
                _ if taskbar != 0
                    && (m == taskbar || m == SHELL_CHANGE && a == taskbar as usize) =>
                {
                    app.extra.icons_state.reset();
                    app.tray = app.notify(NIM_ADD);
                    app.alerts(true);
                    if !app.tray {
                        app.show()
                    }
                    continue;
                }
                _ => (),
            }
        }
        TranslateMessage(&msg);
        if msg.hwnd == h
            && matches!(
                msg.message,
                WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK | WM_SYSCOMMAND
            )
        {
            app = desktop::during(app, || {
                DispatchMessageW(&msg);
            });
            app.finish_native_move();
        } else {
            DispatchMessageW(&msg);
        }
    }
    app
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "live-check"))]
mod live;
