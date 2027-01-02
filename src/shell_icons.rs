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

// WeChat may register the first instance by a per-image GUID, then use
// HWND + uID 0 for the other instances. A hidden UID still owns its slot
// (S_FALSE). It must not become a second candidate for the shared GUID.
fn unique_guid_owner(hosted: &[u32], owners: &[(u32, bool)]) -> Option<u32> {
    if hosted.len() != owners.len()
        || hosted
            .iter()
            .any(|id| owners.iter().filter(|(pid, _)| pid == id).count() != 1)
        || owners.iter().any(|(id, _)| !hosted.contains(id))
    {
        return None;
    }
    let mut missing = owners.iter().filter_map(|(id, uid)| (!*uid).then_some(*id));
    let id = missing.next()?;
    missing.next().is_none().then_some(id)
}

fn wechat_tray(class: &str) -> bool {
    class.ends_with("TrayIconMessageWindowClass")
}

unsafe extern "system" fn collect_wechat(h: HWND, data: LPARAM) -> BOOL {
    if wechat_tray(&detect::class(h)) {
        let windows = &mut *(data as *mut Vec<(u32, HWND)>);
        windows.push((pid(h), h));
    }
    1
}

pub(crate) unsafe fn wechat_guid_owner(hosted: &[u32]) -> Option<u32> {
    let exe = image(*hosted.first()?)?;
    if !exe
        .rsplit('\\')
        .next()
        .is_some_and(|name| platform_for(name) == Some(0))
    {
        return None;
    }
    let mut windows = Vec::<(u32, HWND)>::new();
    if EnumWindows(Some(collect_wechat), &mut windows as *mut _ as _) == 0 {
        return None;
    }
    let mut owners = Vec::new();
    for (id, h) in windows {
        // Also check hidden peers, which scan(false) deliberately skips.
        let path = image(id)?;
        if !path.eq_ignore_ascii_case(&exe) {
            continue;
        }
        let mut r = zeroed();
        let uid = Address::Window(h as usize, 0);
        owners.push((id, Shell_NotifyIconGetRect(&uid.icon(), &mut r) >= 0));
    }
    unique_guid_owner(hosted, &owners)
}

unsafe extern "system" fn visit(h: HWND, p: LPARAM) -> BOOL {
    let (id, k, out) = &mut *(p as *mut (u32, usize, Vec<Address>));
    if pid(h) != *id {
        return 1;
    }
    let c = detect::class(h);
    let uid = match *k {
        0 if wechat_tray(&c) => 0,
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

// This is a manual recovery action. Never force a hidden Qt frame visible:
// the native HWND can be visible while the chat view remains suspended.
// Leave attachment to the regular visible-window picker.
impl App {
    pub(crate) fn blank_weixin(&self) -> Option<&Hosted> {
        self.items
            .iter()
            .find(|v| v.c.kind == 0 && v.avatar.is_empty() && v.watch.always_blank())
    }
    pub(crate) unsafe fn request_weixin_recovery(&mut self) {
        let expected = self.extra.paths[0].clone();
        if !launch::supports(0, std::path::Path::new(&expected)) || !self.list.is_empty() {
            self.status = "请先刷新独立窗口列表".into();
            return;
        }
        let blank = self
            .blank_weixin()
            .map(|v| (v.c.pid, v.c.h as usize, v.frame as usize, v.c.start));
        let mounted: Vec<_> = self.items.iter().map(|v| v.c.pid).collect();
        let token = std::sync::Arc::new(());
        let weak = std::sync::Arc::downgrade(&token);
        let since = Instant::now();
        let job = std::thread::Builder::new()
            .name("Strata Weixin".into())
            .spawn(move || {
                let mut owners = Vec::<(u32, HWND)>::new();
                if EnumWindows(Some(collect_wechat), &mut owners as *mut _ as _) == 0 {
                    return;
                }
                owners.retain(|(id, _)| {
                    image(*id).is_some_and(|p| p.eq_ignore_ascii_case(&expected))
                });
                let ids: Vec<_> = owners.iter().map(|(id, _)| *id).collect();
                for (id, owner) in owners {
                    if ids.iter().filter(|p| **p == id).count() != 1
                        || !blank.map_or_else(|| !mounted.contains(&id), |b| b.0 == id)
                    {
                        continue;
                    }
                    let Some(start) = detect::process_time(id) else {
                        continue;
                    };
                    let Some(address) = locate(id, 0, wechat_guid_owner(&ids) == Some(id)) else {
                        continue;
                    };
                    let valid = || {
                        weak.strong_count() != 0
                            && since.elapsed() < Duration::from_secs(3)
                            && pid(owner) == id
                            && wechat_tray(&detect::class(owner))
                            && detect::process_time(id) == Some(start)
                            && blank.is_none_or(|(_, h, parent, t)| {
                                t == start
                                    && pid(h as HWND) == id
                                    && GetParent(h as HWND) as usize == parent
                            })
                    };
                    if valid() {
                        let _ = access::open_client_icon(0, address, valid);
                    }
                    break;
                }
            });
        if job.is_ok() {
            self.extra.wx_recovery = Some(token);
            self.status = if blank.is_some() {
                "请点完成查看微信，仍空白时请双击微信托盘图标"
            } else {
                "主窗打开后请点刷新发现，未打开时请双击微信托盘图标"
            }
            .into();
        } else {
            self.status = "请从托盘打开微信主窗口".into();
        }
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
    // Rebuilding the native WeChat notification can make a previously
    // hidden slot visible again. Check that slot on a real count change,
    // without enumerating all windows or the registry on every blink.
    pub(super) unsafe fn reapply(&self, id: u32) {
        if let Some(m) = self.masks.iter().find(|m| m.id == id) {
            if m.address.present() && m.current() {
                m.address.change(true);
            }
        }
    }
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
        let wx: Vec<_> = self
            .items
            .iter()
            .filter(|v| v.c.kind == 0)
            .map(|v| v.c.pid)
            .collect();
        let wx_guid = if !separate.iter().any(|v| v.kind == 0) {
            wechat_guid_owner(&wx)
        } else {
            None
        };
        let may_use_guid = |c: &Candidate| {
            if c.kind == 0 {
                wx_guid == Some(c.pid)
            } else {
                unique(c.kind)
            }
        };
        let state = &mut self.extra.icons_state;
        state.masks.retain(|m| {
            m.current()
                && eligible(m.id)
                && (!matches!(m.address, Address::Guid(_))
                    || self
                        .items
                        .iter()
                        .any(|v| v.c.pid == m.id && may_use_guid(&v.c)))
        });
        for v in &self.items {
            if !eligible(v.c.pid) {
                continue;
            }
            if state.masks.iter().any(|m| m.id == v.c.pid) {
                state.reapply(v.c.pid);
                continue;
            }
            if let Some(address) = locate(v.c.pid, v.c.kind, may_use_guid(&v.c)) {
                if !state.masks.iter().any(|m| m.address == address)
                    && v.c.valid()
                    && detect::process_time(v.c.pid) == Some(v.c.start)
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
fn wechat_guid_matches_only_the_remaining_verified_process() {
    assert_eq!(
        unique_guid_owner(&[11, 12], &[(12, false), (11, true)]),
        Some(12)
    );
    assert_eq!(unique_guid_owner(&[11], &[(11, false)]), Some(11));
    assert_eq!(
        unique_guid_owner(&[11, 12], &[(11, false), (12, false)]),
        None
    );
    assert_eq!(
        unique_guid_owner(&[11, 12], &[(11, true), (12, true)]),
        None
    );
    assert_eq!(unique_guid_owner(&[11], &[(11, false), (12, true)]), None);
    assert_eq!(
        unique_guid_owner(&[11, 12], &[(11, false), (11, true)]),
        None
    );
    assert_eq!(
        unique_guid_owner(&[11, 11], &[(11, false), (12, true)]),
        None
    );
    assert_eq!(unique_guid_owner(&[11], &[(12, false)]), None);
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

#[cfg(all(test, feature = "live-check"))]
#[test]
#[ignore = "opt-in, briefly hide and restore the verified second WeChat slot"]
fn wechat_guid_roundtrip() {
    assert_eq!(
        std::env::var("STRATA_TEST_WECHAT_ICON").as_deref(),
        Ok("roundtrip")
    );
    unsafe {
        let main = FindWindowW(w(CLASS).as_ptr(), null());
        assert!(!main.is_null() && Address::Window(main as usize, 1).present());
        let mut hosted = (pid(main), Vec::<(usize, HWND)>::new());
        EnumWindows(Some(live::collect_hosted), &mut hosted as *mut _ as _);
        let ids = hosted
            .1
            .iter()
            .filter(|(kind, _)| *kind == 0)
            .map(|(_, wnd)| pid(*wnd))
            .collect::<Vec<_>>();
        assert_eq!(ids.len(), 2);
        assert!(!scan(false).iter().any(|c| c.kind == 0));
        let id = wechat_guid_owner(&ids).expect("no unambiguous GUID owner");
        let address = locate(id, 0, true).expect("GUID slot already hidden or absent");
        assert!(matches!(address, Address::Guid(_)) && address.present());
        let guard = Mask {
            address,
            id,
            start: detect::process_time(id).unwrap(),
        };
        assert!(guard.current());
        let accepted = address.change(true);
        let until = Instant::now() + Duration::from_millis(350);
        while accepted && address.present() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(15));
        }
        let hidden = !address.present();
        drop(guard);
        let until = Instant::now() + Duration::from_secs(1);
        while !address.present() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        let restored = address.present();
        println!("WeChat GUID native hide accepted={accepted} hidden={hidden} restored={restored}");
        assert!(restored && accepted && hidden);
    }
}
