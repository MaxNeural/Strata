use super::*;
use std::path::Path;
pub fn supports(k: usize, path: &Path) -> bool {
    supported(k)
        && APPS.get(k).is_some_and(|a| {
            a.1.split(';')
                .any(|s| path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(s)))
        })
}
// Accept a path or an icon resource index, never a command line or a URL.
fn registration_path(value: &str) -> Option<PathBuf> {
    let value = value.trim();
    let value = match value.rsplit_once(',') {
        Some((file, n)) if n.trim().parse::<i32>().is_ok() => file.trim_end(),
        _ => value,
    };
    let value = if let Some(rest) = value.strip_prefix('"') {
        rest.strip_suffix('"')?
    } else {
        value
    };
    let bytes = value.as_bytes();
    if bytes.len() < 4
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || !matches!(bytes[2], b'\\' | b'/')
        || value[2..].contains([':', '"', '\n', '\r', '\0'])
    {
        return None;
    }
    let p = PathBuf::from(value);
    if !p.is_absolute() || p.components().any(|c| c == std::path::Component::ParentDir) {
        return None;
    }
    Some(p)
}
unsafe fn registry_path(root: HKEY, sub: &[u16], name: Option<&str>, view: u32) -> Option<PathBuf> {
    let mut buf = [0u16; 2048];
    let mut bytes = std::mem::size_of_val(&buf) as u32;
    let field = name.map(w);
    if RegGetValueW(
        root,
        sub.as_ptr(),
        field.as_ref().map_or(null(), |s| s.as_ptr()),
        RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | view,
        null_mut(),
        buf.as_mut_ptr() as _,
        &mut bytes,
    ) != 0
    {
        return None;
    }
    let s = String::from_utf16(&buf[..buf.iter().position(|c| *c == 0)?]).ok()?;
    registration_path(&s)
}
pub(crate) unsafe fn installed(k: usize) -> Option<PathBuf> {
    if !supported(k) {
        return None;
    }
    let names = APPS.get(k)?.1;
    let valid = |p: &PathBuf| supports(k, p) && p.is_file();
    for name in names.split(';') {
        let sub = w(&format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{name}"
        ));
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            for view in [0, RRF_SUBKEY_WOW6432KEY] {
                if let Some(path) = registry_path(root, &sub, None, view).filter(valid) {
                    return Some(path);
                }
            }
        }
    }
    // Some installers only register the icon location in the 32-bit uninstall
    // view. Consult specific product keys; never run the uninstaller string.
    let products: &[&str] = match k {
        0 => &["Weixin", "WeChat"],
        3 => &["DingTalk", "DingDing"],
        4 => &["企业微信", "WXWork", "WeCom"],
        _ => return None,
    };
    for key in products {
        let sub = w(&format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{key}"
        ));
        for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
            for view in [0, RRF_SUBKEY_WOW6432KEY] {
                if let Some(path) =
                    registry_path(root, &sub, Some("DisplayIcon"), view).filter(valid)
                {
                    return Some(path);
                }
                if let Some(dir) = registry_path(root, &sub, Some("InstallLocation"), view) {
                    if let Some(path) = names.split(';').map(|exe| dir.join(exe)).find(valid) {
                        return Some(path);
                    }
                }
            }
        }
    }
    let dirs: &[&str] = match k {
        0 => &[
            r"Tencent\Weixin",
            r"Tencent\WeChat",
            r"Weixin",
            r"Tencent\WeChat\WeChat",
        ],
        3 => &[r"DingTalk", r"DingDing", r"Alibaba\DingTalk"],
        4 => &[r"WXWork", r"Tencent\WXWork", r"WeCom"],
        _ => &[],
    };
    for env in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        let Some(base) = std::env::var_os(env) else {
            continue;
        };
        for dir in dirs {
            for name in names.split(';') {
                let path = Path::new(&base).join(dir).join(name);
                if path.is_file() {
                    return Some(path);
                }
            }
        }
    }
    None
}
pub fn launched<'a>(
    kind: usize,
    old: &[(usize, u32, u64)],
    current: &'a [Candidate],
) -> Result<Option<&'a Candidate>, ()> {
    let mut arrivals = current
        .iter()
        .filter(|v| v.kind == kind && !old.contains(&v.identity()));
    let first = arrivals.next();
    if arrivals.next().is_some() {
        return Err(());
    }
    Ok(first)
}
fn launcher(file: &Path) -> bool {
    file.file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("DingtalkLauncher.exe"))
}
pub fn deadline(kind: usize) -> u64 {
    if kind == 3 {
        90
    } else {
        120
    }
}

// Only show a known native frame. Hidden Qt splash, browser and shadow
// windows must never be promoted merely because the process is running.
unsafe extern "system" fn find_native(h: HWND, data: LPARAM) -> BOOL {
    if IsWindowVisible(h) != 0
        || !GetParent(h).is_null()
        || !GetWindow(h, GW_OWNER).is_null()
        || GetWindowLongW(h, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0
        || GetWindowLongW(h, GWL_STYLE) as u32 & WS_CHILD != 0
    {
        return 1;
    }
    let class = detect::class(h).to_ascii_lowercase();
    if !matches!(
        class.as_str(),
        "standardframe_dingtalk"
            | "dingtalkstandardframe"
            | "dingtalkmainwindow"
            | "dingtalkmainwnd"
    ) || detect::normal_size(h).0 < 500
        || IsHungAppWindow(h) != 0
    {
        return 1;
    }
    let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid(h));
    if proc.is_null() {
        return 1;
    }
    let mut path = [0u16; 1024];
    let mut len = 1024;
    let ok = QueryFullProcessImageNameW(proc, 0, path.as_mut_ptr(), &mut len);
    CloseHandle(proc);
    if ok != 0
        && supports(
            3,
            Path::new(&String::from_utf16_lossy(&path[..len as usize])),
        )
    {
        (*(data as *mut Vec<HWND>)).push(h);
    }
    1
}
pub unsafe fn wake_ding() -> bool {
    let mut windows = Vec::<HWND>::new();
    EnumWindows(Some(find_native), &mut windows as *mut _ as _);
    if let [h] = windows.as_slice() {
        return ShowWindowAsync(*h, SW_RESTORE) != 0;
    }
    false
}
impl App {
    pub unsafe fn use_existing(&mut self, k: usize) -> bool {
        if !supported(k) {
            return false;
        }
        let list = scan(false);
        self.extra.wake_request = None;
        match launched(k, &[], &list) {
            Ok(None) => {
                // A second click on a single-instance client must not start an
                // impossible wait for a window we already own. Keep Weixin's
                // multi-account launch available.
                if k != 0 {
                    if let Some(i) = self
                        .items
                        .iter()
                        .position(|v| v.c.kind == k && v.c.valid() && GetParent(v.c.h) == v.frame)
                    {
                        self.extra.wait = None;
                        self.extra.wake_request = None;
                        self.selected = i;
                        self.scroll = i;
                        self.extra.filter = false;
                        self.page = 0;
                        return true;
                    }
                }
                false
            }
            Ok(Some(c)) => {
                self.extra.wait = None;
                if !self.manual_admin(std::slice::from_ref(c)) {
                    self.choose(c.clone());
                }
                true
            }
            Err(()) => {
                self.extra.wait = None;
                self.replace_list(list);
                self.offset = self.list.iter().position(|c| c.kind == k).unwrap_or(0);
                self.status = format!("发现多个{}窗口，请选择要接入的账号", APPS[k].0);
                true
            }
        }
    }
    pub unsafe fn find_apps(&mut self) {
        self.discover_icons();
        for k in PLATFORMS {
            let saved = self.cfg["paths"][k]
                .as_str()
                .map(PathBuf::from)
                .filter(|p| p.is_absolute() && supports(k, p) && p.is_file());
            let running = PathBuf::from(&self.extra.paths[k]);
            let known = if k == 3 {
                installed(k).filter(|p| launcher(p)).or(saved)
            } else {
                saved
            }
            .or_else(|| (supports(k, &running) && running.is_file()).then_some(running))
            .or_else(|| installed(k));
            if let Some(p) = known {
                let path = p.to_string_lossy().into_owned();
                if !self.extra.icons[k].is_null() {
                    self.extra.paths[k] = path;
                    continue;
                }
                let mut icon = null_mut();
                if ExtractIconExW(w(&path).as_ptr(), 0, &mut icon, null_mut(), 1) == 1 {
                    self.extra.icons[k] = icon
                }
                self.extra.paths[k] = path;
            }
        }
    }
    pub unsafe fn start_app(&mut self, k: usize, path: PathBuf) {
        if !path.is_absolute() || !supports(k, &path) || !path.is_file() {
            self.status = "请选择对应平台的主程序".into();
            return;
        }
        self.extra.baseline = scan(false)
            .iter()
            .map(|v| (v.h as usize, v.pid, v.start))
            .collect();
        self.extra.wake_request = None;
        self.extra.wait = None;
        self.extra.ding_background = k == 3 && ding_tray().is_some();
        if k == 3 && wake_ding() {
            self.extra.last_launch_scan = None;
            self.extra.wake_tried = false;
            self.extra.wait = Some((3, std::time::Instant::now()));
            self.status = "正在恢复钉钉主窗口".into();
            return;
        }
        if let Some(v) = path.parent() {
            let mut command = std::process::Command::new(&path);
            command.current_dir(v);
            if k == 3 && launcher(&path) {
                command.arg("/run:desktop");
            }
            if command.spawn().is_ok() {
                self.extra.last_launch_scan = None;
                self.extra.wake_tried = false;
                self.extra.wait = Some((k, std::time::Instant::now()));
                self.extra.paths[k] = path.to_string_lossy().into_owned();
                self.cfg["paths"] = json!(self.extra.paths);
                self.status = format!("正在启动或唤醒{}", APPS[k].0);
                self.save();
                return;
            }
        }
        self.extra.retry_launch = Some(k);
        self.status = "启动失败，按住 Shift 点击平台可重新选择路径".into()
    }
}
#[test]
fn supported_paths() {
    assert!(supports(
        3,
        Path::new(r"C:\Program Files\DingTalk\DingtalkLauncher.exe")
    ));
    assert!(!supports(2, Path::new(r"D:\Lark.exe")));
    assert!(!supports(1, Path::new("QQ.exe.bat")));
    assert!(!supports(4, Path::new(r"C:\QQ.exe")));
}

#[test]
fn handles_quoted_install_paths_and_icon_indexes() {
    for s in [
        r#""D:\示例 路径\Weixin.exe""#,
        r#""D:\示例 路径\Weixin.exe",-3"#,
        r"D:\示例 路径\Weixin.exe,0",
    ] {
        assert_eq!(
            registration_path(s).as_deref(),
            Some(Path::new(r"D:\示例 路径\Weixin.exe"))
        );
    }
    for s in [
        r#""D:\WXWork.exe" /run"#,
        r"\\server\share\Weixin.exe",
        "https://host/WeChat.exe",
        r"..\WXWork.exe",
        r"D:\foo\..\DingTalk.exe",
        r"C:\file.txt:Weixin.exe",
        r"C:WeChat.exe",
    ] {
        assert!(registration_path(s).is_none());
    }
    assert!(!supports(
        4,
        &registration_path(r"D:\WXWork.exe /run").unwrap()
    ));
}

#[test]
fn attach_only_a_single_new_window_of_the_requested_kind() {
    let sample = |kind, handle: usize, start| Candidate {
        h: handle as _,
        pid: 12,
        start,
        name: String::new(),
        kind,
        exe: String::new(),
    };
    let old = [sample(3, 2, 10).identity()];
    let mut windows = vec![sample(0, 1, 10), sample(3, 2, 10)];
    assert!(matches!(launched(3, &old, &windows), Ok(None)));
    windows.push(sample(3, 2, 11));
    assert_eq!(launched(3, &old, &windows).unwrap().unwrap().start, 11);
    windows.push(sample(3, 3, 14));
    assert!(launched(3, &old, &windows).is_err());
    assert!(matches!(launched(4, &old, &windows), Ok(None)));
}

unsafe fn ding_tray() -> Option<(HWND, u32)> {
    let owner = FindWindowW(w("CTrayUIMgr_ClassName").as_ptr(), null());
    if owner.is_null() {
        return None;
    }
    let id = pid(owner);
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
    if process.is_null() {
        return None;
    }
    let mut name = [0u16; 1024];
    let mut len = 1024;
    let read = QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut len);
    CloseHandle(process);
    if read == 0
        || !supports(
            3,
            Path::new(&String::from_utf16_lossy(&name[..len as usize])),
        )
    {
        return None;
    }
    Some((owner, id))
}
pub unsafe fn wake_tray() -> Option<std::sync::Arc<()>> {
    let (owner, id) = ding_tray()?;
    let token = std::sync::Arc::new(());
    let weak = std::sync::Arc::downgrade(&token);
    let handle = owner as usize;
    let start = std::time::Instant::now();
    std::thread::Builder::new()
        .name("Strata DingTalk".into())
        .spawn(move || {
            let _did = access::open_ding_icon(handle as _, || {
                weak.strong_count() != 0
                    && start.elapsed().as_millis() < 3000
                    && pid(handle as _) == id
            });
            #[cfg(all(test, feature = "live-check"))]
            println!("Shell DingTalk button invoked={}", _did.is_some());
        })
        .ok()?;
    Some(token)
}
