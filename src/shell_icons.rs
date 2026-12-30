//! Reversible visibility for the notification icons of attached client windows.
//! Use documented shell state changes only. Never delete an icon, send a
//! click to the taskbar, modify Explorer's registry or read another process.
use super::*;
use std::time::{Duration, Instant};
use windows_sys::core::GUID;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Address {
    Window(usize, u32),
    Guid(u128),
}

fn parse_guid(raw: &str) -> Option<u128> {
    let s = raw.strip_prefix('{')?.strip_suffix('}')?;
    if s.len() != 36 || s.split('-').map(str::len).ne([8, 4, 4, 4, 12]) {
        return None;
    }
    let bytes = s.replace('-', "");
    if !bytes.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u128::from_str_radix(&bytes, 16).ok().filter(|n| *n != 0)
}
impl Address {
    pub(crate) unsafe fn icon(self) -> NOTIFYICONIDENTIFIER {
        let mut id: NOTIFYICONIDENTIFIER = zeroed();
        id.cbSize = size_of::<NOTIFYICONIDENTIFIER>() as _;
        match self {
            Self::Window(h, k) => {
                id.hWnd = h as _;
                id.uID = k;
            }
            Self::Guid(g) => {
                id.guidItem = GUID::from_u128(g);
            }
        }
        id
    }
    pub unsafe fn present(self) -> bool {
        let mut rect: RECT = zeroed();
        Shell_NotifyIconGetRect(&self.icon(), &mut rect) == 0
            && rect.right > rect.left
            && rect.bottom > rect.top
    }
    unsafe fn change(self, hide: bool) -> bool {
        let mut n: NOTIFYICONDATAW = zeroed();
        n.cbSize = size_of::<NOTIFYICONDATAW>() as _;
        n.uFlags = NIF_STATE;
        n.dwStateMask = NIS_HIDDEN;
        n.dwState = if hide { NIS_HIDDEN } else { 0 };
        match self {
            Self::Window(h, k) => {
                n.hWnd = h as _;
                n.uID = k;
            }
            Self::Guid(g) => {
                n.uFlags |= NIF_GUID;
                n.guidItem = GUID::from_u128(g);
            }
        }
        Shell_NotifyIconW(NIM_MODIFY, &n) != 0
    }
}
unsafe fn image(id: u32) -> Option<String> {
    let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
    if p.is_null() {
        return None;
    }
    let mut path = [0u16; 2048];
    let mut n = path.len() as u32;
    let ok = QueryFullProcessImageNameW(p, 0, path.as_mut_ptr(), &mut n);
    CloseHandle(p);
    if ok == 0 {
        return None;
    }
    String::from_utf16(&path[..n as usize]).ok()
}

unsafe fn field(key: HKEY, child: &[u16], name: &str) -> Option<String> {
    let mut buf = [0u16; 2048];
    let mut bytes = std::mem::size_of_val(&buf) as u32;
    if RegGetValueW(
        key,
        child.as_ptr(),
        w(name).as_ptr(),
        RRF_RT_REG_SZ,
        null_mut(),
        buf.as_mut_ptr() as _,
        &mut bytes,
    ) != 0
    {
        return None;
    }
    String::from_utf16(&buf[..buf.iter().position(|c| *c == 0)?]).ok()
}

// Only mask a GUID when a single live icon was resolved for the exact image.
// Do not reuse a stale identifier from a previous installation or another user.
pub unsafe fn registered(id: u32) -> Vec<Address> {
    let Some(exe) = image(id) else {
        return Vec::new();
    };
    let mut root = null_mut();
    if RegOpenKeyExW(
        HKEY_CURRENT_USER,
        w(r"Control Panel\NotifyIconSettings").as_ptr(),
        0,
        KEY_READ,
        &mut root,
    ) != 0
    {
        return Vec::new();
    }
    let mut out = Vec::new();
    for index in 0..4096 {
        let mut sub = [0u16; 128];
        let mut n = 127;
        if RegEnumKeyExW(
            root,
            index,
            sub.as_mut_ptr(),
            &mut n,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        ) != 0
        {
            break;
        }
        if !field(root, &sub, "ExecutablePath").is_some_and(|v| v.eq_ignore_ascii_case(&exe)) {
            continue;
        }
        if let Some(g) = field(root, &sub, "IconGuid").and_then(|s| parse_guid(&s)) {
            let addr = Address::Guid(g);
            if addr.present() && !out.contains(&addr) {
                out.push(addr);
            }
        }
    }
    RegCloseKey(root);
    out
}

unsafe extern "system" fn visit(h: HWND, p: LPARAM) -> BOOL {
    let (id, k, out) = &mut *(p as *mut (u32, usize, Vec<Address>));
    if pid(h) != *id {
        return 1;
    }
    let c = detect::class(h);
    let uid = match *k {
        0 if c.ends_with("WxTrayIconMessageWindowClass")
            || c.ends_with("TrayIconMessageWindowClass") =>
        {
            0
        }
        3 if c == "CTrayUIMgr_ClassName" => 1000,
        _ => return 1,
    };
    let addr = Address::Window(h as usize, uid);
    if addr.present() {
        out.push(addr);
    }
    1
}
pub unsafe fn locate(id: u32, kind: usize, unique: bool) -> Option<Address> {
    let mut search = (id, kind, Vec::<Address>::new());
    if !supported(kind) {
        return None;
    }
    EnumWindows(Some(visit), &mut search as *mut _ as _);
    if search.2.is_empty() && unique {
        search.2 = registered(id);
    }
    if let [addr] = search.2.as_slice() {
        Some(*addr)
    } else {
        None
    }
}

struct Mask {
    address: Address,
    id: u32,
    start: u64,
}
impl Mask {
    unsafe fn current(&self) -> bool {
        detect::process_time(self.id) == Some(self.start)
            && match self.address {
                Address::Window(h, _) => pid(h as _) == self.id,
                Address::Guid(_) => true,
            }
    }
}
impl Drop for Mask {
    fn drop(&mut self) {
        unsafe {
            if self.current() {
                self.address.change(false);
            }
        }
    }
}
#[derive(Default)]
pub struct Icons {
    masks: Vec<Mask>,
    checked: Option<Instant>,
}
impl Icons {
    #[cfg(all(test, feature = "live-check"))]
    pub fn masked(&self, id: u32) -> bool {
        self.masks.iter().any(|m| m.id == id)
    }
    pub fn recheck(&mut self) {
        self.checked = None;
    }
    pub fn release(&mut self, id: u32) {
        self.masks.retain(|m| m.id != id);
        self.checked = None;
    }
    pub fn reset(&mut self) {
        self.masks.clear();
        self.checked = None;
    }
}
impl App {
    pub unsafe fn sync_tray_icons(&mut self, force: bool) {
        if !self.tray || !self.on("combine_tray") || self.items.is_empty() {
            self.extra.icons_state.reset();
            return;
        }
        if !force
            && self
                .extra
                .icons_state
                .checked
                .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        self.extra.icons_state.checked = Some(Instant::now());
        let separate = scan(false);
        let badge = self.on("badge");
        let ok = |v: &Hosted| {
            supported(v.c.kind)
                && v.c.valid()
                && GetParent(v.c.h) == v.frame
                && !v.watch.paused
                && !separate.iter().any(|c| c.pid == v.c.pid)
                && (!badge || v.watch.reliable())
        };
        let unique = |k| {
            self.items.iter().filter(|v| v.c.kind == k).count() == 1
                && !separate.iter().any(|c| c.kind == k)
        };
        let eligible = |id| {
            self.items.iter().any(|v| v.c.pid == id)
                && self.items.iter().filter(|v| v.c.pid == id).all(ok)
        };
        let state = &mut self.extra.icons_state;
        state.masks.retain(|m| {
            m.current()
                && eligible(m.id)
                && (!matches!(m.address, Address::Guid(_))
                    || self
                        .items
                        .iter()
                        .any(|v| v.c.pid == m.id && unique(v.c.kind)))
        });
        for v in &self.items {
            if !eligible(v.c.pid) {
                continue;
            }
            if let Some(m) = state.masks.iter().find(|m| m.id == v.c.pid) {
                if m.address.present() {
                    m.address.change(true);
                }
                continue;
            }
            if let Some(address) = locate(v.c.pid, v.c.kind, unique(v.c.kind)) {
                if !state.masks.iter().any(|m| m.address == address)
                    && v.c.valid()
                    && GetParent(v.c.h) == v.frame
                    && !matches!(address, Address::Window(h, _) if pid(h as _) != v.c.pid)
                    && address.change(true)
                {
                    state.masks.push(Mask {
                        address,
                        id: v.c.pid,
                        start: v.c.start,
                    });
                }
            }
        }
    }
}

#[test]
fn strict_icon_address() {
    assert_eq!(
        parse_guid("{12345678-abcd-EFAB-9876-1234567890ab}"),
        Some(0x12345678abcdefab98761234567890ab)
    );
    assert!(parse_guid("{00000000-0000-0000-0000-000000000000}").is_none());
    assert!(parse_guid("1234").is_none());
}
