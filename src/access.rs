//! Read bounded, public accessibility metadata only. No chat text, clipboard,
//! keystroke history, user-data directories or process memory are needed.
#![allow(non_upper_case_globals)]
use super::*;
use sha2::{Digest, Sha256};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use windows::Win32::{Foundation::HWND as Handle, System::Com::*, UI::Accessibility::*};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicProfile {
    pub id: String,
    pub region: Option<[i32; 4]>,
}

pub fn id_for(kind: usize, name: &str) -> Option<String> {
    let name = name.trim().trim_matches('\u{200b}').trim();
    if kind >= 4
        || name.is_empty()
        || name.chars().count() > 64
        || name.chars().any(char::is_control)
    {
        return None;
    }
    let name = name
        .trim_start_matches("我的头像，")
        .trim_start_matches("头像，")
        .trim_start_matches("头像：")
        .trim_start_matches("头像:")
        .trim_end_matches("的头像")
        .trim();
    let canonical = name.to_lowercase();
    if name.is_empty()
        || matches!(
            canonical.as_str(),
            "avatar"
                | "user avatar"
                | "profile"
                | "account"
                | "profile picture"
                | "user"
                | "个人中心"
                | "头像"
                | "我的头像"
                | "个人头像"
                | "账号头像"
                | "个人资料"
                | "我"
                | "我的"
                | "消息"
                | "微信"
                | "钉钉"
                | "微信头像"
                | "显示个人资料"
                | "菜单"
                | "设置"
                | "账户"
                | "个人信息"
                | "侧边栏"
                | "快捷入口"
                | "通讯录"
                | "聊天"
                | "搜索"
                | "企业微信"
                | "文件"
                | "主菜单"
                | "微信团队"
                | "收藏"
                | "更多"
                | "个人状态"
                | "在线"
        )
    {
        return None;
    }
    let mut h = Sha256::new();
    h.update(b"FocusWindowRust/profile/v1\0");
    h.update([kind as u8]);
    h.update(canonical.as_bytes());
    let id = format!("{:x}", h.finalize());
    Some(format!("{kind}:{}", &id[..32]))
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
unsafe fn with_uia<T>(
    h: HWND,
    pid_expected: u32,
    read: impl FnOnce(&IUIAutomation2, &IUIAutomationElement) -> Option<T>,
) -> Option<T> {
    if !valid(h, pid_expected) {
        return None;
    }
    CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
    let _com = Apartment;
    let api: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
    let _ = api.SetConnectionTimeout(350);
    let _ = api.SetTransactionTimeout(250);
    let root = api.ElementFromHandle(Handle(h)).ok()?;
    if root.CurrentProcessId().ok()? as u32 != pid_expected {
        return None;
    }
    read(&api, &root)
}
unsafe fn valid(h: HWND, id: u32) -> bool {
    !h.is_null() && IsWindow(h) != 0 && pid(h) == id && IsHungAppWindow(h) == 0
}

#[derive(Clone, Copy)]
struct Region {
    origin: POINT,
    dpi: i32,
}
impl Region {
    unsafe fn new(h: HWND) -> Option<Self> {
        let mut origin: POINT = zeroed();
        if ClientToScreen(h, &mut origin) == 0 {
            return None;
        }
        Some(Self {
            origin,
            dpi: GetDpiForWindow(h).clamp(96, 480) as i32,
        })
    }
    unsafe fn bounds(self, e: &IUIAutomationElement) -> Option<[i32; 4]> {
        let r = e.CurrentBoundingRectangle().ok()?;
        let scale = |x: i32, y: i32| (((x as i64 - y as i64) * 96) / self.dpi as i64) as i32;
        Some([
            scale(r.left, self.origin.x),
            scale(r.top, self.origin.y),
            scale(r.right, self.origin.x),
            scale(r.bottom, self.origin.y),
        ])
    }
}
/// Walk only branches intersecting the indicated top-left navigation region.
/// Control type / rectangle / automation id are checked before reading any name.
unsafe fn walk<T>(
    api: &IUIAutomation2,
    root: &IUIAutomationElement,
    region: Region,
    bounds: [i32; 4],
    mut inspect: impl FnMut(&IUIAutomationElement, [i32; 4], UIA_CONTROLTYPE_ID) -> Option<T>,
) -> Option<T> {
    let walker = api.RawViewWalker().ok()?;
    let mut stack = vec![(root.clone(), 0)];
    let deadline = Instant::now() + Duration::from_millis(650);
    let mut left = 140;
    while let Some((parent, depth)) = stack.pop() {
        if depth >= 16 {
            continue;
        }
        let mut next = walker.GetFirstChildElement(&parent);
        while let Ok(e) = next {
            if left == 0 || Instant::now() > deadline {
                return None;
            }
            left -= 1;
            let r = region.bounds(&e).unwrap_or([0; 4]);
            let visible = r[2] > r[0] && r[3] > r[1];
            if !visible
                || (r[0] < bounds[2] && r[1] < bounds[3] && r[2] > bounds[0] && r[3] > bounds[1])
            {
                let ty = e.CurrentControlType().unwrap_or(UIA_CustomControlTypeId);
                if visible {
                    if let Some(t) = inspect(&e, r, ty) {
                        return Some(t);
                    }
                }
                if !matches!(
                    ty,
                    UIA_EditControlTypeId
                        | UIA_DocumentControlTypeId
                        | UIA_TextControlTypeId
                        | UIA_ListItemControlTypeId
                ) {
                    stack.push((e.clone(), depth + 1));
                }
            }
            next = walker.GetNextSiblingElement(&e);
        }
    }
    None
}
pub unsafe fn profile(h: HWND, id: u32, kind: usize) -> Option<PublicProfile> {
    if kind >= 4 {
        return None;
    }
    let region = Region::new(h)?;
    with_uia(h, id, |api, root| {
        walk(api, root, region, [0, 0, 86, 100], |e, r, ty| {
            let [l, t, right, b] = r;
            let width = right - l;
            let height = b - t;
            if !(0..=42).contains(&l)
                || !(0..=64).contains(&t)
                || !(18..=64).contains(&width)
                || !(18..=64).contains(&height)
                || (width - height).abs() > 10
                || !matches!(
                    ty,
                    UIA_ButtonControlTypeId | UIA_ImageControlTypeId | UIA_CustomControlTypeId
                )
            {
                return None;
            }
            let marker = format!(
                "{} {}",
                e.CurrentAutomationId().unwrap_or_default(),
                e.CurrentClassName().unwrap_or_default()
            )
            .to_lowercase();
            let avatar = [
                "avatar",
                "headimg",
                "profilephoto",
                "selfportrait",
                "userportrait",
                "headphoto",
                "headicon",
                "头像",
            ]
            .iter()
            .any(|s| marker.contains(s));
            // Strict geometry fallback for otherwise anonymous avatar buttons.
            if !avatar
                && (ty != UIA_ButtonControlTypeId
                    || width < 26
                    || b > 78
                    || right > 68
                    || l < 3
                    || t < 3)
            {
                return None;
            }
            if !valid(h, id) || e.CurrentProcessId().ok()? as u32 != id {
                return None;
            }
            let nick = e.CurrentName().ok()?.to_string();
            Some(PublicProfile {
                id: id_for(kind, &nick)?,
                region: Some(r),
            })
        })
    })
}
#[test]
fn platform_keys() {
    assert_eq!(id_for(0, "昵称的头像"), id_for(0, "头像：昵称"));
    assert_ne!(id_for(0, "测试 1"), id_for(1, "测试 1"));
    assert_ne!(id_for(2, "AAA"), id_for(2, "BBB"));
    for name in ["头像", "我的头像", "企业微信", "聊天", "Profile", ""] {
        assert!(id_for(0, name).is_none())
    }
    assert!(id_for(4, "Test").is_none());
    assert!(!id_for(0, "私人昵称").unwrap().contains("私人昵称"));
}

unsafe fn marker(e: &IUIAutomationElement) -> String {
    // Inspect identifiers, never the accessible name of a conversation.
    format!(
        "{} {}",
        e.CurrentClassName().unwrap_or_default(),
        e.CurrentAutomationId().unwrap_or_default()
    )
    .to_lowercase()
}
#[derive(Default, Clone, Copy, Debug)]
pub struct Navigation {
    pub message: Option<[i32; 4]>,
    pub other: Option<[i32; 4]>,
}
fn role(tag: &str) -> i8 {
    if has(
        tag,
        &[
            "qianwen",
            "aichat",
            "assistant",
            "aibot",
            "copilot",
            "ai_assist",
            "appcenter",
            "workbench",
            "calendar",
            "千问",
            "智能助理",
        ],
    ) {
        return -1;
    }
    if has(
        tag,
        &[
            "messagetab",
            "message_tab",
            "navmessage",
            "nav_message",
            "imtab",
            "im_tab",
            "sessiontab",
            "tab_im",
            "sidebarchat",
            "conversationtab",
            "tab.chat",
            "tab.message",
            "chat_tab",
            "navchat",
            "nav_chat",
            "messagebutton",
            "chatsbutton",
            "消息按钮",
            "会话入口",
            "消息导航",
        ],
    ) {
        return 1;
    }
    0
}
pub unsafe fn navigation(h: HWND, id: u32) -> Option<Navigation> {
    let r = Region::new(h)?;
    with_uia(h, id, |api, root| {
        let mut nav = Navigation::default();
        walk::<()>(api, root, r, [0, 32, 170, 219], |v, a, ty| {
            let [x, y, b, c] = a;
            if !matches!(
                ty,
                UIA_ButtonControlTypeId
                    | UIA_CustomControlTypeId
                    | UIA_TabItemControlTypeId
                    | UIA_ListItemControlTypeId
                    | UIA_MenuItemControlTypeId
            ) || !(0..=58).contains(&x)
                || !(30..=196).contains(&y)
                || b > 174
                || !(16..=78).contains(&(c - y))
                || b - x < 16
            {
                return None;
            }
            match role(&marker(v)) {
                -1 => {
                    if nav.other.is_none() {
                        nav.other = Some(a)
                    }
                }
                1 => nav.message = Some(a),
                _ => {}
            }
            None
        });
        Some(nav)
    })
}
fn has(s: &str, needles: &[&str]) -> bool {
    needles.iter().any(|x| s.contains(x))
}
fn chat_list(s: &str) -> bool {
    has(
        s,
        &[
            "sessionlist",
            "session_list",
            "conversationlist",
            "conversation_list",
            "chatlist",
            "recentchats",
            "recentlist",
            "im-list",
            "chat_list",
            "会话列表",
            "聊天列表",
        ],
    ) && !has(
        s,
        &[
            "contact",
            "search",
            "history",
            "groupmember",
            "filelist",
            "assistant",
            "mute",
            "archive",
        ],
    )
}
fn ordinary_unread(s: &str) -> bool {
    has(
        s,
        &[
            "unreadbadge",
            "unreadcount",
            "unread-count",
            "unread_dot",
            "unread-badge",
            "unread_badge",
            "unread-message",
            "unreadmark",
            "unreadmsg",
            "unread_message",
            "unreadicon",
            "未读角标",
            "未读消息",
        ],
    ) && !muted(s)
}
fn muted(s: &str) -> bool {
    has(
        s,
        &[
            "muted",
            "mute",
            "silent",
            "dnd",
            "no-disturb",
            "nodisturb",
            "disturbfree",
            "blocked",
            "quiet",
            "免打扰",
            "折叠",
            "assistant",
            "qianwen",
            "pinnedgroup",
            "unreadcount=0",
            "unread-count=0",
            "unreadcount:0",
            "announcement",
            "workbench",
            "serviceaccount",
            "subscription",
            "contact",
            "search",
            "archive",
            "folded",
            "disabled",
            "notifications-off",
        ],
    )
}
unsafe fn first_unread(
    api: &IUIAutomation2,
    root: &IUIAutomationElement,
    r: Region,
    id: u32,
    h: HWND,
    active: &impl Fn() -> bool,
    found_list: &mut bool,
) -> Option<(i32, IUIAutomationElement)> {
    let mut best = None;
    let start = Instant::now();
    let walker = api.RawViewWalker().ok()?;
    let mut probes = 0;
    walk::<()>(api, root, r, [28, 38, 435, 1650], |e, rect, ty| {
        if !active() {
            return None;
        }
        if !matches!(
            ty,
            UIA_ListItemControlTypeId
                | UIA_DataItemControlTypeId
                | UIA_TreeItemControlTypeId
                | UIA_CustomControlTypeId
                | UIA_ButtonControlTypeId
        ) {
            return None;
        }
        let [x, y, bottom_x, bottom_y] = rect;
        if !(25..=240).contains(&x)
            || y < 36
            || !(140..=430).contains(&(bottom_x - x))
            || !(42..=115).contains(&(bottom_y - y))
            || best.as_ref().is_some_and(|(pos, _)| *pos <= y)
            || e.CurrentIsOffscreen().ok()?.as_bool()
            || !e.CurrentIsEnabled().ok()?.as_bool()
        {
            return None;
        }
        let parent = walker.GetParentElement(e).ok()?;
        if !chat_list(&marker(&parent)) || e.CurrentProcessId().ok()? as u32 != id {
            return None;
        }
        let bounds = r.bounds(&parent)?;
        if x < bounds[0] || bottom_x > bounds[2] || y < bounds[1] || bottom_y > bounds[3] {
            return None;
        }
        *found_list = true;
        let mut hints = marker(e);
        let mut child = walker.GetFirstChildElement(e);
        let mut budget = 28;
        while let Ok(v) = child {
            if budget == 0 || start.elapsed() > Duration::from_millis(800) {
                return None;
            }
            budget -= 1;
            if !v.CurrentIsOffscreen().ok()?.as_bool() {
                let a = r.bounds(&v)?;
                if a[0] >= x
                    && a[1] >= y
                    && a[2] <= bottom_x
                    && a[3] <= bottom_y
                    && a[2] > a[0]
                    && a[3] > a[1]
                {
                    hints.push(' ');
                    hints.push_str(&marker(&v));
                }
            }
            child = walker.GetNextSiblingElement(&v);
        }
        if muted(&hints) || !active() {
            return None;
        }
        if let Ok(item) =
            e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
        {
            if item.CurrentIsSelected().ok()?.as_bool() {
                return None;
            }
        }
        let signal = ordinary_unread(&hints)
            || if probes < 7 && start.elapsed().as_millis() < 550 {
                probes += 1;
                badge::row_number(h, rect)
            } else {
                false
            };
        if signal {
            best = Some((y, e.clone()))
        }
        None
    });
    best
}
// This path only runs for an explicit unread action. It never clicks screen
// coordinates. Require a supported UIA pattern and revalidate the target.
unsafe fn perform(e: &IUIAutomationElement, active: &impl Fn() -> bool) -> Option<()> {
    if !active() || e.CurrentIsOffscreen().ok()?.as_bool() || !e.CurrentIsEnabled().ok()?.as_bool()
    {
        return None;
    }
    if let Ok(pattern) =
        e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
    {
        if !pattern.CurrentIsSelected().ok()?.as_bool() && active() {
            pattern.Select().ok()?;
        } else {
            return None;
        }
    } else {
        let action = e
            .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            .ok()?;
        if !active() {
            return None;
        }
        action.Invoke().ok()?;
    }
    Some(())
}
unsafe fn message_tab(
    api: &IUIAutomation2,
    root: &IUIAutomationElement,
    r: Region,
    id: u32,
    active: &impl Fn() -> bool,
) -> Option<()> {
    let tab = walk(api, root, r, [0, 30, 172, 218], |e, rect, ty| {
        let [x, y, right, bottom] = rect;
        if !active()
            || !matches!(
                ty,
                UIA_TabItemControlTypeId
                    | UIA_ButtonControlTypeId
                    | UIA_ListItemControlTypeId
                    | UIA_CustomControlTypeId
            )
            || !(0..=58).contains(&x)
            || !(30..=196).contains(&y)
            || right > 174
            || !(16..=78).contains(&(bottom - y))
            || right - x < 16
            || e.CurrentProcessId().ok()? as u32 != id
            || role(&marker(e)) != 1
        {
            return None;
        }
        Some(e.clone())
    })?;
    perform(&tab, active)
}
unsafe fn route_visible(child: HWND, id: u32, current: &impl Fn() -> bool) -> Option<()> {
    with_uia(child, id, |api, root| {
        let mut found_list = false;
        let mut r = Region::new(child)?;
        let mut target = first_unread(api, root, r, id, child, current, &mut found_list);
        if target.is_none() && !found_list && current() {
            message_tab(api, root, r, id, current)?;
            for _ in 0..2 {
                std::thread::sleep(Duration::from_millis(145));
                if !current() {
                    return None;
                }
                r = Region::new(child)?;
                target = first_unread(api, root, r, id, child, current, &mut found_list);
                if found_list || target.is_some() {
                    break;
                }
            }
        }
        let (top, item) = target?;
        if !current() || r.bounds(&item)?[1] != top || item.CurrentProcessId().ok()? as u32 != id {
            return None;
        }
        perform(&item, current)
    })
}
#[cfg(test)]
pub unsafe fn try_test_route(h: HWND, id: u32, allow: bool) -> bool {
    route_visible(h, id, &|| allow && valid(h, id)).is_some()
}
impl App {
    pub fn cancel_route(&self) {
        self.extra.route.fetch_add(1, Ordering::SeqCst);
    }
    pub unsafe fn open_visible(&self, i: usize) {
        let v = &self.items[i];
        if v.c.kind >= 5 || !v.c.valid() {
            return;
        }
        let ticket = self.extra.route.clone();
        let request = ticket.fetch_add(1, Ordering::SeqCst) + 1;
        let (main, child, id, start) = (self.h as usize, v.c.h as usize, v.c.pid, v.c.start);
        let _ = std::thread::Builder::new()
            .name("Strata unread activation".into())
            .spawn(move || {
                let child = child as HWND;
                let main = main as HWND;
                let deadline = Instant::now() + Duration::from_secs(2);
                let current = || {
                    Instant::now() <= deadline
                        && ticket.load(Ordering::SeqCst) == request
                        && GetForegroundWindow() == main
                        && IsIconic(main) == 0
                        && IsChild(main, child) != 0
                        && IsWindowVisible(child) != 0
                        && valid(child, id)
                };
                std::thread::sleep(Duration::from_millis(110));
                if !current() || detect::process_time(id) != Some(start) {
                    return;
                }
                let _ = route_visible(child, id, &current);
            });
    }
}
#[test]
fn route_filters() {
    assert_eq!(role("navmessagebutton"), 1);
    assert_eq!(role("assistant_messagetab"), -1);
    assert_eq!(role("userlist"), 0);
    assert!(chat_list("recent conversation_list"));
    assert!(ordinary_unread("session unreadbadge"));
    for s in [
        "unreadbadge muted",
        "silent unreadicon",
        "unreadcount=0",
        "unreadcount nodisturb",
        "qianwen unreadbadge",
        "chatrow",
        "unreadbadge 免打扰",
    ] {
        assert!(!ordinary_unread(s))
    }
    assert!(!chat_list("search_chatlist"));
}

// Invoke only the registered client button in Explorer. A menu, notification,
// toast, login page or stale/occluded rectangle is never an acceptable target.
pub unsafe fn open_ding_icon(owner: HWND, active: impl Fn() -> bool) -> Option<()> {
    let id = pid(owner);
    open_client_icon(
        3,
        shell_icons::Address::Window(owner as usize, 1000),
        || active() && pid(owner) == id && detect::class(owner) == "CTrayUIMgr_ClassName",
    )
}

fn tray_button(kind: usize, name: &str) -> bool {
    let s = name.trim().to_ascii_lowercase();
    match kind {
        0 => ["微信", "wechat", "weixin"].iter().any(|word| {
            s.strip_prefix(word).is_some_and(|suffix| {
                suffix.is_empty() || suffix.starts_with([' ', '(', '（', '\n'])
            })
        }),
        3 => s.starts_with("钉钉") || s.starts_with("dingtalk"),
        _ => false,
    }
}

#[test]
fn tray_button_excludes_other_platforms_and_helpers() {
    for name in ["微信", "WeChat", "Weixin (1)", "微信（2）"] {
        assert!(tray_button(0, name));
    }
    for name in [
        "企业微信",
        "微信输入法",
        "微信开发者工具",
        "微信读书",
        "WeChatWork",
        "钉钉",
        "",
    ] {
        assert!(!tray_button(0, name));
    }
    assert!(tray_button(3, "DingTalk"));
    assert!(!tray_button(3, "WeChat"));
}

pub(crate) unsafe fn open_client_icon(
    kind: usize,
    address: shell_icons::Address,
    active: impl Fn() -> bool,
) -> Option<()> {
    let rect = || -> Option<RECT> {
        if !active() {
            return None;
        }
        let icon = address.icon();
        let mut r: RECT = zeroed();
        if Shell_NotifyIconGetRect(&icon, &mut r) != 0
            || !(8..=216).contains(&(r.right - r.left))
            || !(8..=216).contains(&(r.bottom - r.top))
        {
            return None;
        }
        Some(r)
    };
    let r = rect()?;
    let point = POINT {
        x: (r.left + r.right) / 2,
        y: (r.top + r.bottom) / 2,
    };
    let under = || GetAncestor(WindowFromPoint(point), GA_ROOT);
    let shell = under();
    if !matches!(
        detect::class(shell).as_str(),
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
    ) {
        return None;
    }
    with_uia(shell, pid(shell), |api, _| {
        let hit = api
            .ElementFromPoint(windows::Win32::Foundation::POINT {
                x: point.x,
                y: point.y,
            })
            .ok()?;
        let walker = api.ControlViewWalker().ok()?;
        let mut element = hit;
        for _ in 0..4 {
            let area = element.CurrentBoundingRectangle().ok()?;
            if area.right - area.left > r.right - r.left + 16
                || area.bottom - area.top > r.bottom - r.top + 16
            {
                return None;
            }
            let name = element.CurrentName().ok()?.to_string();
            if tray_button(kind, &name)
                && element.CurrentProcessId().ok()? as u32 == pid(shell)
                && element.CurrentIsEnabled().ok()?.as_bool()
                && !element.CurrentIsOffscreen().ok()?.as_bool()
            {
                let current = rect()?;
                if under() != shell
                    || PtInRect(&current, point) == 0
                    || !scan(false).iter().all(|v| v.kind != kind)
                    || !active()
                {
                    return None;
                }
                if let Ok(invoke) =
                    element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                {
                    return invoke.Invoke().ok();
                }
                if let Ok(legacy) = element
                    .GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
                        UIA_LegacyIAccessiblePatternId,
                    )
                {
                    return legacy.DoDefaultAction().ok();
                }
            }
            element = walker.GetParentElement(&element).ok()?;
        }
        None
    })
}
