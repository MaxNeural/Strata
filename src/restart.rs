use super::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
const ID: &str = "STRATA_UPGRADE_SESSION";
#[derive(Serialize, Deserialize, Clone, Debug, Eq, PartialEq)]
pub struct Window {
    pub handle: usize,
    pub pid: u32,
    pub start: u64,
    pub kind: usize,
    pub selected: bool,
}
impl Window {
    pub fn matches(&self, c: &Candidate) -> bool {
        self.handle == c.h as usize
            && self.pid == c.pid
            && self.start == c.start
            && self.kind == c.kind
    }
}
#[derive(Serialize, Deserialize)]
pub struct Session {
    pub pid: u32,
    pub start: u64,
    pub hash: String,
    pub targets: Vec<Window>,
}
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}
impl Session {
    pub unsafe fn capture(app: &App, exe: &Path) -> releases::Result<Self> {
        let mut targets = vec![];
        for (i, v) in app.items.iter().enumerate() {
            if !v.c.valid() || detect::process_time(v.c.pid) != Some(v.c.start) {
                continue;
            }
            targets.push(Window {
                handle: v.c.h as _,
                pid: v.c.pid,
                start: v.c.start,
                kind: v.c.kind,
                selected: i == app.selected,
            });
        }
        let bytes = fs::read(exe).map_err(|_| "无法读取当前版本")?;
        let pid = GetCurrentProcessId();
        Ok(Self {
            pid,
            start: detect::process_time(pid).ok_or("无法验证启动时间")?,
            hash: format!("{:x}", Sha256::digest(bytes)),
            targets,
        })
    }
    pub fn backup(&self, exe: &Path) -> PathBuf {
        exe.with_extension(format!("exe.fw-{}-{}.old", self.pid, self.start))
    }
    fn event(&self) -> Vec<u16> {
        w(&format!(r"Local\Strata.Ready.{}.{}", self.pid, self.start))
    }
    pub unsafe fn launch(&self, exe: &Path) -> releases::Result<()> {
        let transfer = serde_json::to_string(self).map_err(|_| "无法保存重启清单")?;
        if transfer.len() > 28000 {
            return Err("窗口过多，请先弹出部分窗口");
        }
        let event = Handle(CreateEventW(null(), 1, 0, self.event().as_ptr()));
        if event.0.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            return Err("无法建立重启通知");
        }
        let mut cmd = std::process::Command::new(exe);
        cmd.env(ID, transfer);
        #[cfg(test)]
        cmd.args(["--exact", "tests::upgrade_fixture"]);
        let child = cmd.spawn().map_err(|_| "新版启动失败")?;
        use std::os::windows::io::AsRawHandle;
        let handles = [event.0, child.as_raw_handle()];
        if WaitForMultipleObjects(2, handles.as_ptr(), 0, 10000) != WAIT_OBJECT_0 {
            return Err("新版未响应，正在回退");
        }
        Ok(())
    }
    pub unsafe fn receive() -> releases::Result<Option<Self>> {
        let Ok(s) = std::env::var(ID) else {
            return Ok(None);
        };
        std::env::remove_var(ID);
        let state: Self = serde_json::from_str(&s).map_err(|_| "重启清单无效")?;
        let exe = std::env::current_exe().map_err(|_| "无法定位当前程序")?;
        let old = state.backup(&exe);
        let proc = Handle(OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            state.pid,
        ));
        if proc.0.is_null()
            || detect::start_time(proc.0) != Some(state.start)
            || !state.valid_backup(&old)
        {
            return Err("旧版本校验失败");
        }
        let ack = Handle(OpenEventW(EVENT_MODIFY_STATE, 0, state.event().as_ptr()));
        if ack.0.is_null()
            || SetEvent(ack.0) == 0
            || WaitForSingleObject(proc.0, 15000) != WAIT_OBJECT_0
        {
            return Err("原进程未退出");
        }
        if state.valid_backup(&old) {
            let _ = fs::remove_file(old);
        }
        Ok(Some(state))
    }
    fn valid_backup(&self, old: &Path) -> bool {
        let Ok(info) = fs::symlink_metadata(old) else {
            return false;
        };
        if !info.is_file() || info.file_type().is_symlink() || info.len() > releases::MAX {
            return false;
        }
        fs::read(old).is_ok_and(|b| format!("{:x}", Sha256::digest(b)) == self.hash)
    }
    pub unsafe fn recover(&self, app: &mut App) {
        let mut active = None;
        let mut missed = 0;
        for target in &self.targets {
            if let Some(c) = host::recheck(target) {
                let count = app.items.len();
                app.choose(c);
                if count == app.items.len() {
                    missed += 1;
                } else if target.selected {
                    active = Some(target.handle as HWND)
                }
            } else if app.items.iter().all(|v| !target.matches(&v.c)) {
                missed += 1;
            }
        }
        if missed > 0 {
            app.status = format!("有 {missed} 个窗口已变化，请在窗口管理中重试")
        }
        app.selected = active
            .and_then(|h| app.items.iter().position(|v| v.c.h == h))
            .unwrap_or(0);
        app.scroll = app.selected;
        app.reload();
        app.layout(true);
    }
}
#[test]
fn skip_changed_clients() {
    let c = Candidate {
        h: 3usize as HWND,
        pid: 4,
        start: 5,
        kind: 3,
        name: String::new(),
        exe: String::new(),
    };
    let mut window = Window {
        handle: 3,
        pid: 4,
        start: 5,
        kind: 3,
        selected: true,
    };
    assert!(window.matches(&c));
    window.start += 1;
    assert!(!window.matches(&c));
    window.start -= 1;
    window.pid += 1;
    assert!(!window.matches(&c));
    window.pid -= 1;
    window.handle += 1;
    assert!(!window.matches(&c));
}
