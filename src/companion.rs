//! A listener for the chosen client's destruction and companion windows. No DLL injection,
//! no keyboard hooks and no access to another process's memory.
use super::*;
use std::{cell::RefCell, collections::HashMap};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};

#[derive(Clone, Copy, Default)]
struct WatchTarget {
    parent: HWND,
    window: HWND,
    last_hint: Option<u32>,
    last_move: Option<u32>,
}
thread_local! {
    // Out-of-context notifications run on the registering message thread.
    static HOSTS:RefCell<HashMap<usize,WatchTarget>>=RefCell::new(HashMap::new());
}

fn allowed(last: &mut Option<u32>, ms: u32, gap: u32) -> bool {
    if last.is_some_and(|t| ms.wrapping_sub(t) < gap) {
        return false;
    }
    *last = Some(ms);
    true
}

// Never read an accessible name, message, title or conversation. These
// events only schedule a recheck on the host thread. Caret movement and
// ordinary edits in the message editor are deliberately ignored.
unsafe extern "system" fn changed(
    hook: HWINEVENTHOOK,
    event: u32,
    h: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    ms: u32,
) {
    if h.is_null() {
        return;
    }
    let item = HOSTS
        .try_with(|map| {
            let mut targets = map.try_borrow_mut().ok()?;
            let target = targets.get_mut(&(hook as usize))?;
            let root = h == target.window;
            let window = object == OBJID_WINDOW && child == 0;
            let (msg, src) = match event {
                EVENT_OBJECT_DESTROY if window && root => (CLIENT_GONE, h),
                EVENT_OBJECT_SHOW if window && !root => (COMPANION, h),
                EVENT_OBJECT_LOCATIONCHANGE
                    if window && root && allowed(&mut target.last_move, ms, 30) =>
                {
                    (ALIGN_CLIENT, h)
                }
                EVENT_OBJECT_STATECHANGE
                | EVENT_OBJECT_NAMECHANGE
                | EVENT_OBJECT_VALUECHANGE
                | EVENT_OBJECT_DESCRIPTIONCHANGE
                    if root
                        && child == 0
                        && matches!(object, OBJID_WINDOW | OBJID_CLIENT)
                        && allowed(&mut target.last_hint, ms, 60) =>
                {
                    (DIRTY_BADGE, h)
                }
                EVENT_SYSTEM_ALERT | EVENT_OBJECT_LIVEREGIONCHANGED
                    if allowed(&mut target.last_hint, ms, 60) =>
                {
                    (CLIENT_NOTICE, target.window)
                }
                _ => return None,
            };
            Some((target.parent, msg, src))
        })
        .ok()
        .flatten();
    if let Some((parent, msg, src)) = item {
        PostMessageW(parent, msg, hook as usize, src as isize);
    }
}

#[derive(Default)]
pub struct Listener([HWINEVENTHOOK; 4]);
impl Listener {
    pub unsafe fn attach(parent: HWND, client: &Candidate) -> Self {
        let process = client.pid;
        let mut hooks = Self::default();
        if process == 0 || process == GetCurrentProcessId() {
            return hooks;
        }
        let ranges = [
            (
                EVENT_OBJECT_DESTROY,
                if matches!(client.kind, 3 | 4) {
                    EVENT_OBJECT_SHOW
                } else {
                    EVENT_OBJECT_DESTROY
                },
            ),
            (EVENT_OBJECT_STATECHANGE, EVENT_OBJECT_VALUECHANGE),
            (EVENT_SYSTEM_ALERT, EVENT_SYSTEM_ALERT),
            (
                EVENT_OBJECT_LIVEREGIONCHANGED,
                EVENT_OBJECT_LIVEREGIONCHANGED,
            ),
        ];
        for (i, (start, end)) in ranges.into_iter().enumerate() {
            if i > 0 && !supported(client.kind) {
                break;
            }
            let hook = SetWinEventHook(
                start,
                end,
                null_mut(),
                Some(changed),
                process,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            if hook.is_null() {
                continue;
            }
            hooks.0[i] = hook;
            HOSTS.with(|m| {
                m.borrow_mut().insert(
                    hook as usize,
                    WatchTarget {
                        parent,
                        window: client.h,
                        ..Default::default()
                    },
                );
            });
        }
        hooks
    }
    pub fn accepts(&self, k: usize) -> bool {
        k != 0 && self.0.iter().any(|hook| *hook as usize == k)
    }
}
impl Drop for Listener {
    fn drop(&mut self) {
        for h in self.0 {
            if !h.is_null() {
                let _ = HOSTS.try_with(|m| m.borrow_mut().remove(&(h as usize)));
                unsafe {
                    UnhookWinEvent(h);
                }
            }
        }
    }
}

#[test]
fn event_coalescing_has_independent_slots_and_survives_clock_wrap() {
    let (mut moves, mut alerts) = (None, None);
    assert!(allowed(&mut moves, u32::MAX - 12, 30));
    assert!(!allowed(&mut moves, 8, 30));
    assert!(allowed(&mut alerts, 8, 60));
    assert!(allowed(&mut moves, 19, 30));
    assert!(!allowed(&mut alerts, 67, 60));
    assert!(allowed(&mut alerts, 68, 60));
}

pub fn candidate(kind: usize, class: &str, ex: u32, owned: bool, orphan_nearby: bool) -> bool {
    let mask = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
    match kind {
        3 if class == "DuiShadowWnd" => owned,
        3 => {
            class.starts_with("Qt")
                && class.ends_with("QWindowToolSaveBits")
                && ex & mask == mask
                && (owned || orphan_nearby)
        }
        4 => owned && matches!(class, "PerryShadowWnd" | "TitleBarWindow"),
        _ => false,
    }
}

// Some WeCom releases create a popup after SetParent, using the new root as
// owner. Only a narrow, aligned title of the correct process is eligible.
pub fn hosted_title(rect: RECT, content: RECT, dpi: i32, ex: u32) -> bool {
    let tol = (4 * dpi / 96).max(3) as u32;
    let height = rect.bottom.saturating_sub(rect.top);
    let required = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
    ex & required == required
        && content.right - content.left >= 280 * dpi / 96
        && (12 * dpi / 96..=48 * dpi / 96).contains(&height)
        && rect.left.abs_diff(content.left) <= tol
        && rect.right.abs_diff(content.right) <= tol
        && rect.top.abs_diff(content.top) <= tol
}

#[test]
fn wecom_reowned_title_is_constrained_to_the_chat_frame() {
    let area = RECT {
        left: 604,
        top: 294,
        right: 2776,
        bottom: 1834,
    };
    let title = RECT {
        bottom: 350,
        right: 2778,
        ..area
    };
    let style = 0x08080080;
    assert!(hosted_title(title, area, 192, style));
    assert!(!hosted_title(RECT { left: 700, ..title }, area, 192, style));
    assert!(!hosted_title(
        RECT {
            bottom: 1000,
            ..title
        },
        area,
        192,
        style
    ));
    assert!(!hosted_title(RECT { top: 340, ..title }, area, 192, style));
    assert!(!hosted_title(title, area, 192, WS_EX_LAYERED));
}
#[test]
fn only_identified_companions() {
    let full = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
    for class in ["TitleBarWindow", "PerryShadowWnd"] {
        assert!(candidate(4, class, 0, true, false));
        assert!(!candidate(4, class, full, false, true));
        assert!(!candidate(3, class, full, true, false));
    }
    let qt = "Qt51514QWindowToolSaveBits";
    assert!(candidate(3, "DuiShadowWnd", 0, true, false));
    assert!(candidate(3, qt, full, false, true));
    assert!(candidate(3, qt, full, true, false));
    assert!(!candidate(3, qt, full, false, false));
    assert!(!candidate(3, qt, full & !WS_EX_TRANSPARENT, true, false));
    for name in [
        "Static",
        "Qt51514QWindowTool",
        "Qt51514QWindowIcon",
        "#32770",
        "settings",
    ] {
        assert!(!candidate(3, name, full, true, true));
        assert!(!candidate(4, name, full, true, true));
    }
}
