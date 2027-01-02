use super::*;
use std::time::Instant;
use windows_sys::Win32::Graphics::GdiPlus::*;
pub const COLORS: [u32; 6] = [0x08775b, 0x405da9, 0xad6044, 0x9463ac, 0xa43662, 0x455a69];
#[derive(Default)]
pub struct Extra {
    pub windows_theme: theme::Windows,
    pub memory: budget::System,
    pub observer_timer: Option<Instant>,
    pub local_images: avatar::LocalImages,
    pub text_cache: typography::TextCache,
    #[cfg(test)]
    pub preview: Option<PathBuf>,
    #[cfg(test)]
    pub badge_probe: Option<Vec<u32>>,
    pub presence: client::Presence,
    pub native_tip: bool,
    pub rail_queued: bool,
    pub verify_badges: bool,
    pub motion: motion::Motion,
    pub slide: Option<sidebar::Slide>,
    pub pending_rail: Option<sidebar::PendingRail>,
    pub badge_backgrounds: Vec<ui::BadgeBackground>,
    pub last_outline: Option<(i32, i32, i32)>,
    pub route: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub alerts: notify::Alerts,
    pub fly: tray::Flyout,
    pub baseline: Vec<(usize, u32, u64)>,
    pub failed: std::collections::HashMap<(usize, u32, u64), String>,
    pub elevated: std::collections::HashSet<(usize, u32, u64)>,
    pub drag: Option<accounts::Drag>,
    pub pressed_toggle: Option<POINT>,
    pub panel_press: Option<Action>,
    pub wait_paint: Option<(usize, u64)>,
    pub focus: Option<Action>,
    pub change_order: bool,
    pub bindings: shortcuts::Bindings,
    pub icons: [HICON; 5],
    pub icons_state: shell_icons::Icons,
    pub paths: [String; 5],
    pub surface: dialog::Surface,
    pub tab: u8,
    pub settings_scroll: i32,
    pub pending_settings: std::collections::BTreeMap<&'static str, Value>,
    pub filter: bool,
    pub record: bool,
    pub keys: Vec<String>,
    pub menu: (i32, i32),
    pub index: usize,
    pub wait: Option<(usize, Instant)>,
    pub retry_launch: Option<usize>,
    pub last_launch_scan: Option<Instant>,
    pub wake_tried: bool,
    pub ding_background: bool,
    pub wake_request: Option<std::sync::Arc<()>>,
    pub wx_recovery: Option<std::sync::Arc<()>>,
    pub edit: HWND,
    pub note: Value,
    pub updates: releases::State,
    pub guard: bool,
    token: usize,
    font: HFONT,
    font_dpi: i32,
}
impl App {
    pub fn account(&self, i: usize) -> String {
        let key = &self.extra.keys[i];
        let name = self.cfg["notes"][key]["name"].as_str().unwrap_or("");
        if name.is_empty() {
            format!("{} {}", self.items[i].c.platform(), self.number(i))
        } else {
            name.to_owned()
        }
    }
    pub unsafe fn keys(&mut self, m: &MSG) -> bool {
        if !matches!(m.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
            return false;
        }
        let k = m.wParam as u32;
        if self.extra.record {
            if k == 27 {
                self.extra.record = false;
                self.refresh();
                return true;
            }
            let mut mods = 0;
            for (vk, mask) in [
                (VK_CONTROL, MOD_CONTROL),
                (VK_MENU, MOD_ALT),
                (VK_SHIFT, MOD_SHIFT),
                (VK_LWIN, MOD_WIN),
                (VK_RWIN, MOD_WIN),
            ] {
                if GetKeyState(vk as i32) < 0 {
                    mods |= mask
                }
            }
            if k == 46 && mods & (MOD_CONTROL | MOD_ALT) == MOD_CONTROL | MOD_ALT {
                self.status = "系统保留组合无法注册".into();
                self.refresh();
            } else if k == 8 || k == 46 {
                self.record_key(0)
            } else if !matches!(k,16..=18|91|92|160..=165) && mods != 0 {
                self.record_key(mods * 256 + k)
            } else if !matches!(k,16..=18|91|92|160..=165) {
                self.status = "请同时按住 Ctrl、Alt、Shift 或 Win".into();
                self.refresh();
            }
            return true;
        }
        if self.page == 5
            && m.hwnd == self.extra.edit
            && matches!(k, 13 | 27)
            && client::composing(m.hwnd)
        {
            return false;
        }
        if m.message == WM_KEYDOWN && self.nav_key(k) {
            return true;
        }
        if self.page == 5 && k == 13 {
            self.action(Action::SaveNote);
            return true;
        }
        false
    }
    pub unsafe fn guard(&mut self) {
        let mut active = false;
        if self.page == 0
            && self.on("guard")
            && self.selected < self.items.len()
            && supported(self.items[self.selected].c.kind)
            && IsIconic(self.h) == 0
            && IsWindowVisible(self.h) != 0
            && GetForegroundWindow() == self.h
        {
            let target = self.items[self.selected].c.h;
            let mut info: GUITHREADINFO = zeroed();
            info.cbSize = size_of::<GUITHREADINFO>() as _;
            if GetGUIThreadInfo(0, &mut info) != 0
                && (info.hwndFocus == target || IsChild(target, info.hwndFocus) != 0)
            {
                active = info.flags & (GUI_INMENUMODE | GUI_INMOVESIZE | GUI_POPUPMENUMODE) == 0
                    && !client::composing(info.hwndFocus);
            }
        }
        if active && !self.extra.guard {
            self.extra.guard = RegisterHotKey(self.h, 2, MOD_NOREPEAT, VK_ESCAPE as _) != 0;
        }
        if !active && self.extra.guard {
            UnregisterHotKey(self.h, 2);
            self.extra.guard = false
        }
    }
    pub unsafe fn sync_extra(&mut self) {
        if self.extra.token == 0 {
            let mut init: GdiplusStartupInput = zeroed();
            init.GdiplusVersion = 1;
            GdiplusStartup(&mut self.extra.token, &init, null_mut());
        }
        self.guard();

        if self.page != 5 && !self.extra.edit.is_null() {
            DestroyWindow(self.extra.edit);
            self.extra.edit = null_mut();
            DeleteObject(self.extra.font);
            self.extra.font = null_mut();
            self.extra.font_dpi = 0;
        }
        if self.page == 5 {
            let (width, height) = self.size();
            let d = self.dpi();
            let first = self.extra.edit.is_null();
            if first {
                let name = self.extra.note["name"].as_str().unwrap_or("").to_owned();
                self.extra.edit = CreateWindowExW(
                    0,
                    w("EDIT").as_ptr(),
                    w(&name).as_ptr(),
                    WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | ES_AUTOHSCROLL as u32,
                    0,
                    0,
                    1,
                    1,
                    self.h,
                    NOTE_FIELD as _,
                    null_mut(),
                    null(),
                );
                if self.extra.edit.is_null() {
                    self.status = "无法创建备注编辑框".into();
                    return;
                }
            }
            SetPropW(
                self.extra.edit,
                w("FW.Theme").as_ptr(),
                if self.dark() {
                    1usize as _
                } else {
                    2usize as _
                },
            );
            if self.extra.font_dpi != d {
                let prev = self.extra.font;
                self.extra.font_dpi = d;
                self.extra.font = CreateFontW(
                    -15 * d / 96,
                    0,
                    0,
                    0,
                    400,
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    5,
                    0,
                    w("Microsoft YaHei UI").as_ptr(),
                );
                SendMessageW(self.extra.edit, WM_SETFONT, self.extra.font as _, 1);
                if !prev.is_null() {
                    DeleteObject(prev);
                }
            }
            if first {
                SendMessageW(self.extra.edit, 0xc5, 256, 0);
                SetFocus(self.extra.edit);
                SendMessageW(self.extra.edit, 0xb1, 0, -1);
            }
            MoveWindow(
                self.extra.edit,
                (width / 2 - 164) * d / 96,
                (height / 2 - 132) * d / 96,
                258 * d / 96,
                24 * d / 96,
                1,
            );
        }
    }
    pub fn graphics_ready(&self) -> bool {
        self.extra.token != 0
    }
    pub unsafe fn cleanup(&mut self) {
        self.stop_sidebar();
        self.settle_rail(true);
        self.extra.icons_state.reset();
        self.hide_tip();
        #[cfg(test)]
        if self.path
            == std::env::temp_dir().join(format!("fw-render-test-{}.json", GetCurrentProcessId()))
        {
            let _ = fs::remove_file(&self.path);
        }
        if !self.extra.font.is_null() {
            DeleteObject(self.extra.font);
            self.extra.font = null_mut();
        }
        for icon in self.extra.icons {
            if !icon.is_null() {
                DestroyIcon(icon);
            }
        }
        self.extra.surface.remove();
        UnregisterHotKey(self.h, 2);
        if self.extra.token != 0 {
            GdiplusShutdown(self.extra.token);
        }
    }
    pub unsafe fn periodic(&mut self) {
        if let Some((kind, start)) = self.extra.wait {
            if self
                .extra
                .last_launch_scan
                .is_some_and(|t| t.elapsed().as_millis() < 250)
            {
                return;
            }
            self.extra.last_launch_scan = Some(Instant::now());
            if start.elapsed().as_secs() >= launch::deadline(kind) {
                self.extra.wait = None;
                self.extra.retry_launch = Some(kind);
                self.extra.last_launch_scan = None;
                self.extra.wake_request = None;
                self.status = if kind == 3 && self.extra.ding_background {
                    "请从托盘打开钉钉主窗，再点「重试」".into()
                } else {
                    format!("请先登录并打开{}主窗，再点「重试」", APPS[kind].0)
                };
                self.refresh();
                return;
            }
            if matches!(self.page, 4 | 5)
                || self.extra.record
                || self.extra.drag.is_some()
                || GetKeyState(VK_LBUTTON as i32) < 0
            {
                return;
            }
            let current = scan(self.all);
            let candidate = match launch::launched(kind, &self.extra.baseline, &current) {
                Result::Ok(Some(c)) => Some(c.clone()),
                Result::Ok(None) => {
                    if kind == 3
                        && self.extra.ding_background
                        && !self.extra.wake_tried
                        && start.elapsed().as_millis() > 1700
                    {
                        self.extra.wake_tried = true;
                        self.status = if launch::wake_ding() {
                            "正在恢复钉钉主窗口"
                        } else if !self.items.iter().any(|v| v.c.kind == 3) && {
                            self.extra.wake_request = launch::wake_tray();
                            self.extra.wake_request.is_some()
                        } {
                            "正在从托盘唤醒钉钉"
                        } else {
                            "钉钉尚未显示主窗，请检查托盘或登录状态"
                        }
                        .into();
                    }
                    if kind == 3 && start.elapsed().as_secs() >= 8 {
                        self.status = if self.extra.ding_background {
                            "后台仍无主窗，请双击钉钉托盘图标后重试"
                        } else {
                            "钉钉首次启动可能较慢，出现登录页请完成登录"
                        }
                        .into();
                    }
                    None
                }
                Err(()) => {
                    self.extra.wait = None;
                    self.extra.wake_request = None;
                    self.status = format!("多个{}窗口，请手动选择", APPS[kind].0);
                    self.page = 3;
                    self.offset = 0;
                    self.sync_extra();
                    self.layout(false);
                    None
                }
            };
            if let Some(c) = candidate {
                self.extra.wait = None;
                self.extra.wake_request = None;
                let size = self.items.len();
                self.choose(c);
                if self.items.len() == size {
                    self.page = 3;
                    self.reload();
                }
                self.show();
                self.sync_extra();
                self.layout(true)
            } else if matches!(self.page, 1 | 3) || self.page == 0 && self.items.is_empty() {
                self.refresh_candidates(current);
                // Probe new windows promptly, but repaint the countdown only
                // when the visible second changes.
                let stamp = (kind, start.elapsed().as_secs());
                if self.page == 3 && self.extra.wait_paint != Some(stamp) {
                    self.extra.wait_paint = Some(stamp);
                    self.refresh();
                }
            }
        }
    }
    // Only read the draft from Strata's own edit. No preview writes to settings.
    pub(crate) unsafe fn draft_name(&self) -> String {
        if self.extra.edit.is_null() {
            return self.extra.note["name"]
                .as_str()
                .unwrap_or("")
                .trim()
                .to_owned();
        }
        let mut text = [0u16; 257];
        let n = GetWindowTextW(self.extra.edit, text.as_mut_ptr(), text.len() as i32);
        String::from_utf16_lossy(&text[..n.max(0) as usize])
            .trim()
            .to_owned()
    }

    pub unsafe fn other(&mut self, a: Action) {
        use Action::*;
        match a {
            Guard => self.toggle("guard"),
            Updates if releases::configured() => {
                self.toggle("updates");
                self.extra.updates.toggle_auto(self.on("updates"));
            }
            Recheck => self.recheck(),
            Check => self.check_action(),
            LocalUpdate => self.local_update(),
            Tab(t) => {
                self.extra.tab = t;
                self.extra.settings_scroll = 0;
            }
            Filter => {
                self.extra.filter = !self.extra.filter;
                self.scroll = 0;
                self.hide_tip()
            }
            Platform(k) => self.launch(k),
            WakeWeixin if self.page == 3 && self.extra.wait.is_none() => {
                self.request_weixin_recovery();
            }
            Min => {
                if let Some(v) = self.items.get_mut(self.selected) {
                    v.remember_focus();
                }
                ShowWindow(self.h, SW_MINIMIZE);
            }
            Max => {
                self.remember();
                ShowWindow(
                    self.h,
                    if IsZoomed(self.h) != 0 {
                        SW_RESTORE
                    } else {
                        SW_MAXIMIZE
                    },
                );
                self.remember();
            }
            Close => {
                PostMessageW(self.h, WM_CLOSE, 0, 0);
            }
            Menu(i) if i < self.items.len() => {
                self.page = 4;
                self.extra.index = i
            }
            Pin(i) if i < self.items.len() => {
                self.reorder(i, 0);
                self.scroll = 0;
                self.page = 0
            }
            Edit(i) if i < self.items.len() => {
                self.by_slot(i);
                self.page = 5;
                self.extra.index = i;
                self.extra.note = self.cfg["notes"][&self.extra.keys[i]].clone();
            }
            SaveNote => {
                if self.page != 5
                    || self.extra.index >= self.items.len()
                    || self.extra.edit.is_null()
                {
                    return;
                }
                let id = self.extra.keys[self.extra.index].clone();
                let n = GetWindowTextLengthW(self.extra.edit);
                if !(0..=32767).contains(&n) {
                    self.status = "备注过长".into();
                    return;
                }
                let mut buf = vec![0u16; n as usize + 1];
                let len = GetWindowTextW(self.extra.edit, buf.as_mut_ptr(), n + 1);
                let name = String::from_utf16_lossy(&buf[..len.max(0) as usize]);
                let original = self.cfg["notes"][&id]["name"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned();
                if name != original && name.trim().encode_utf16().count() > 16 {
                    self.status = "备注过长，最多 16 个 UTF-16 单元".into();
                    return;
                }
                if self.extra.note["mode"] == 2
                    && !self.extra.note["path"]
                        .as_str()
                        .is_some_and(|p| self.extra.local_images.validate(p))
                {
                    self.status = "请先选择有效的本地头像图片".into();
                    return;
                }
                if !self.bind(&id, shortcuts::code(&self.extra.note["key"])) {
                    return;
                }
                self.extra.note["name"] = json!(if name == original {
                    name.as_str()
                } else {
                    name.trim()
                });
                let previous = self.cfg.clone();
                let old_key = shortcuts::code(&self.cfg["notes"][&id]["key"]);
                if let Some(o) = self.extra.note.as_object_mut() {
                    o.remove("fingerprint");
                }
                self.cfg["notes"][&id] = self.extra.note.clone();
                if !self.persist() {
                    self.cfg = previous;
                    self.bind(&id, old_key);
                    self.status = "未能保存设置，已撤销更改".into();
                    return;
                }
                self.items[self.extra.index].watch.edited = true;
                self.items[self.extra.index].watch.refresh_avatar();
                self.assign_number(self.extra.index);
                if self.extra.note["mode"].as_u64().unwrap_or(0) != 0 {
                    self.items[self.extra.index].avatar.clear()
                }
                self.page = 0
            }
            DefaultNote => {
                SetWindowTextW(self.extra.edit, w("").as_ptr());
            }
            Color(i) => self.extra.note["color"] = json!(i),
            Avatar(i) => self.extra.note["mode"] = json!(i),
            Pick => {
                let mut f: OPENFILENAMEW = zeroed();
                let mut path = [0u16; 1024];
                let filter = w("图片\0*.png;*.jpg;*.jpeg;*.bmp\0");
                f.lStructSize = size_of::<OPENFILENAMEW>() as _;
                f.hwndOwner = self.h;
                f.lpstrFile = path.as_mut_ptr();
                f.nMaxFile = 1024;
                f.lpstrFilter = filter.as_ptr();
                f.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR;
                if GetOpenFileNameW(&mut f) != 0 {
                    let chosen = String::from_utf16_lossy(
                        &path[..path.iter().position(|v| *v == 0).unwrap_or(0)],
                    );
                    if !self.extra.local_images.validate(&chosen) {
                        self.status = "无法读取图片，请改选 PNG、JPEG 或 BMP".into();
                        return;
                    }
                    self.extra.note["path"] = json!(chosen);
                    self.extra.note["mode"] = json!(2);
                }
            }
            _ => (),
        }
    }
}

// Read only icon resources for supported, running desktop clients.
impl App {
    pub unsafe fn discover_icons(&mut self) {
        use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return;
        }
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as _;
        let mut ok = Process32FirstW(snap, &mut entry);
        while ok != 0 {
            let name = String::from_utf16_lossy(
                &entry.szExeFile[..entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0)],
            );
            if let Some(k) = platform_for(&name) {
                if self.extra.icons[k].is_null() {
                    let proc =
                        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
                    if !proc.is_null() {
                        let mut path = [0u16; 1024];
                        let mut len = 1023;
                        if QueryFullProcessImageNameW(proc, 0, path.as_mut_ptr(), &mut len) != 0 {
                            let mut icon = null_mut();
                            if ExtractIconExW(path.as_ptr(), 0, &mut icon, null_mut(), 1) == 1 {
                                self.extra.icons[k] = icon;
                            }
                            self.extra.paths[k] = String::from_utf16_lossy(&path[..len as usize]);
                        }
                        CloseHandle(proc);
                    }
                }
            }
            ok = Process32NextW(snap, &mut entry);
        }
        CloseHandle(snap);
    }
}
