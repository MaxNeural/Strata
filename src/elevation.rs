//! Voluntary, interactive restart of this executable. Never called by auto-attach.
//! The command line carries numeric window identities only. Both sides verify
//! the initiating instance, wait for acknowledgement and re-scan supported apps.
use super::*;
use restart::{Session, Window};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};

type Result<T> = releases::Result<T>;
const FLAG: &str = "--elevated-resume";
struct Owned(HANDLE);
impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}
pub unsafe fn elevated(id: u32) -> Option<bool> {
    let proc = Owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id));
    if proc.0.is_null() {
        return None;
    }
    let mut token = Owned(null_mut());
    if OpenProcessToken(proc.0, TOKEN_QUERY, &mut token.0) == 0 {
        return None;
    }
    let mut level: TOKEN_ELEVATION = zeroed();
    let mut count = 0;
    if GetTokenInformation(
        token.0,
        TokenElevation,
        &mut level as *mut _ as _,
        size_of::<TOKEN_ELEVATION>() as _,
        &mut count,
    ) == 0
    {
        return None;
    }
    Some(level.TokenIsElevated != 0)
}
pub unsafe fn requires_admin(c: &Candidate) -> bool {
    supported(c.kind)
        && c.valid()
        && elevated(GetCurrentProcessId()) == Some(false)
        && elevated(c.pid) == Some(true)
}
fn arguments(s: &Session) -> Result<String> {
    if s.targets.is_empty() || s.targets.len() > 128 || s.targets.iter().any(|w| !supported(w.kind))
    {
        return Err("请先弹出其他类型的窗口，再重试接入");
    }
    let mut v = format!("{FLAG} {} {}", s.pid, s.start);
    for t in &s.targets {
        v.push_str(&format!(
            " {} {} {} {} {}",
            t.handle, t.pid, t.start, t.kind, t.selected as u8
        ))
    }
    Ok(v)
}
fn parse(input: &str) -> Option<Session> {
    let body = input.strip_prefix(FLAG)?.strip_prefix(' ')?;
    if body.len() > 16000 || !body.bytes().all(|b| b == b' ' || b.is_ascii_digit()) {
        return None;
    }
    let mut chunks = body.split_whitespace();
    let mut s = Session {
        pid: chunks.next()?.parse().ok()?,
        start: chunks.next()?.parse().ok()?,
        targets: vec![],
        hash: String::new(),
    };
    if s.pid == 0 || s.start == 0 {
        return None;
    }
    while let Some(h) = chunks.next() {
        let t = Window {
            handle: h.parse().ok()?,
            pid: chunks.next()?.parse().ok()?,
            start: chunks.next()?.parse().ok()?,
            kind: chunks.next()?.parse().ok()?,
            selected: match chunks.next()? {
                "1" => true,
                "0" => false,
                _ => return None,
            },
        };
        if !supported(t.kind)
            || t.pid == 0
            || t.handle == 0
            || t.start == 0
            || s.targets.len() >= 128
            || s.targets
                .iter()
                .any(|v| v.handle == t.handle || v.selected && t.selected)
        {
            return None;
        }
        s.targets.push(t);
    }
    (!s.targets.is_empty()).then_some(s)
}
fn name(s: &Session, step: u8) -> Vec<u16> {
    w(&format!(
        r"Local\Strata.Admin.{}.{}.{}",
        s.pid, s.start, step
    ))
}
unsafe fn new_event(s: &Session, step: u8) -> Result<Owned> {
    SetLastError(0);
    let e = Owned(CreateEventW(null(), 1, 0, name(s, step).as_ptr()));
    if e.0.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
        Err("无法建立接入确认通道")
    } else {
        Ok(e)
    }
}
unsafe fn same_image(parent: HANDLE, exe: &Path) -> bool {
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    QueryFullProcessImageNameW(parent, 0, path.as_mut_ptr(), &mut len) != 0
        && exe
            .as_os_str()
            .encode_wide()
            .eq(path[..len as usize].iter().copied())
}
pub unsafe fn receive() -> Result<Option<Session>> {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new(FLAG)) {
        return Ok(None);
    }
    let raw = std::env::args_os()
        .skip(1)
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ");
    if elevated(GetCurrentProcessId()) != Some(true) {
        return Err("未取得管理员权限");
    }
    let s = parse(&raw).ok_or("窗口清单无效")?;
    accept(&s)?;
    Ok(Some(s))
}
unsafe fn accept(s: &Session) -> Result<()> {
    let parent = Owned(OpenProcess(
        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
        0,
        s.pid,
    ));
    let exe = std::env::current_exe().map_err(|_| "无法定位应用")?;
    if parent.0.is_null()
        || detect::start_time(parent.0) != Some(s.start)
        || !same_image(parent.0, &exe)
    {
        return Err("启动方校验失败");
    }
    let ready = Owned(OpenEventW(EVENT_MODIFY_STATE, 0, name(s, 0).as_ptr()));
    let done = Owned(OpenEventW(
        SYNCHRONIZATION_SYNCHRONIZE,
        0,
        name(s, 1).as_ptr(),
    ));
    if ready.0.is_null() || done.0.is_null() || SetEvent(ready.0) == 0 {
        return Err("旧版无响应");
    }
    if WaitForSingleObject(done.0, 20000) != WAIT_OBJECT_0
        || WaitForSingleObject(parent.0, 15000) != WAIT_OBJECT_0
    {
        return Err("原窗口仍在运行");
    }
    Ok(())
}
unsafe fn relaunch(app: &mut App, targets: &[Candidate]) -> Result<()> {
    if app.extra.updates.running() {
        return Err("请先完成或取消更新");
    }
    let exe = std::env::current_exe().map_err(|_| "无法定位应用")?;
    let mut session = Session::capture(app, &exe)?;
    let mut select = targets.len() == 1 || session.targets.is_empty();
    if select {
        for w in &mut session.targets {
            w.selected = false;
        }
    }
    let old_len = session.targets.len();
    for c in targets {
        if !supported(c.kind)
            || !c.valid()
            || detect::process_time(c.pid) != Some(c.start)
            || !GetParent(c.h).is_null()
        {
            continue;
        }
        session.targets.push(Window {
            handle: c.h as _,
            pid: c.pid,
            start: c.start,
            kind: c.kind,
            selected: select,
        });
        select = false;
    }
    if session.targets.len() == old_len {
        return Err("候选窗口已变化，请刷新列表");
    }
    let args = w(&arguments(&session)?);
    let ready = new_event(&session, 0)?;
    let done = new_event(&session, 1)?;
    let verb = w("runas");
    let file: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let mut info: SHELLEXECUTEINFOW = zeroed();
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as _;
    info.hwnd = app.h;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = args.as_ptr();
    info.nShow = SW_SHOWNORMAL;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
        return Err("管理员重启未获确认，当前窗口保持不变");
    }
    let child = Owned(info.hProcess);
    let waiting = [ready.0, child.0];
    if WaitForMultipleObjects(2, waiting.as_ptr(), 0, 12000) != WAIT_OBJECT_0 {
        return Err("管理员实例未就绪，当前窗口保持不变");
    }
    app.remember();
    if !app.persist() {
        return Err("无法保存设置，已取消重启");
    }
    if !app.restore_all() || SetEvent(done.0) == 0 {
        session.targets.truncate(old_len);
        session.recover(app);
        return Err("无法安全恢复全部窗口，已取消重启");
    }
    app.notify(NIM_DELETE);
    app.release_key("");
    DestroyWindow(app.h);
    Ok(())
}
impl App {
    // Returns true only when the request has been handled here.
    pub unsafe fn manual_admin(&mut self, targets: &[Candidate]) -> bool {
        if !targets.iter().any(|c| requires_admin(c)) {
            return false;
        }
        let msg=w("所选客户端以管理员身份运行。是否以管理员身份重新启动 Strata，并恢复已接入的聊天窗口？\n\nWindows 将请求确认。只会重新打开本程序。");
        if MessageBoxW(
            self.h,
            msg.as_ptr(),
            w("需要相同的权限级别").as_ptr(),
            MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONQUESTION,
        ) == IDOK
        {
            if let Err(e) = relaunch(self, targets) {
                self.status = e.into();
                self.refresh()
            }
        } else {
            self.status = "已取消接入，客户端保持独立".into();
            self.refresh()
        }
        true
    }
}
#[test]
fn numeric_resume_only() {
    let mut s = Session {
        pid: 24,
        start: 387,
        hash: String::new(),
        targets: vec![Window {
            handle: 4,
            pid: 123,
            start: 44,
            kind: 4,
            selected: true,
        }],
    };
    let wire = arguments(&s).unwrap();
    assert_eq!(parse(&wire).unwrap().targets, s.targets);
    for suffix in [" 1", " 5 4 3 5 0", " 4 1 3 2 0", " 9 1 2 0 1", " /force"] {
        assert!(parse(&format!("{wire}{suffix}")).is_none());
    }
    s.targets[0].kind = 5;
    assert!(arguments(&s).is_err());
    unsafe {
        let pid = GetCurrentProcessId();
        assert!(elevated(pid).is_some());
        assert!(same_image(
            GetCurrentProcess(),
            &std::env::current_exe().unwrap()
        ));
        assert!(!same_image(GetCurrentProcess(), Path::new("other.exe")));
    }
}
