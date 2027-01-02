use super::*;
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::HWND as WH,
        System::Com::*,
        UI::{
            Shell::{ITaskbarList3, TaskbarList},
            WindowsAndMessaging::HICON as WI,
        },
    },
};

pub struct Apartment;
impl Apartment {
    pub unsafe fn enter() -> Option<Self> {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .ok()
            .map(|_| Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

#[derive(Default)]
pub struct Alerts {
    taskbar: Option<ITaskbarList3>,
    total: Option<u32>,
    unknown: bool,
    pub lit: bool,
    pub mark: HICON,
    ticks: u8,
    quiet: Option<Vec<Muted>>,
    size: i32,
    list: String,
}
impl Drop for Alerts {
    fn drop(&mut self) {
        unsafe {
            if !self.mark.is_null() {
                DestroyIcon(self.mark);
            }
        }
    }
}
#[cfg(test)]
mod checks;
mod icon;

#[derive(Clone, Copy)]
struct Muted {
    identity: (usize, u32, u64),
    known: Option<u32>,
}
impl Alerts {
    // A reminder belongs to the attached window, never its transient row,
    // account label or the sum. Going from 2+1 to 1+2 is a new reminder.
    fn update_quiet(&mut self, items: &[Hosted]) -> bool {
        let Some(muted) = self.quiet.as_mut() else {
            return false;
        };
        muted.retain(|m| {
            items
                .iter()
                .any(|v| v.c.identity() == m.identity && (v.unread != 0 || v.watch.stale.is_some()))
        });
        let mut wake = false;
        for v in items
            .iter()
            .filter(|v| v.unread != 0 && v.watch.stale.is_none())
        {
            let Some(m) = muted.iter_mut().find(|m| m.identity == v.c.identity()) else {
                wake = true;
                break;
            };
            // A dot resolving to a number is not proof of another message.
            if !v.watch.unknown {
                if m.known.is_some_and(|n| v.unread > n) {
                    wake = true;
                    break;
                }
                m.known = Some(v.unread);
            }
        }
        if wake || muted.is_empty() {
            self.quiet = None;
        }
        wake
    }

    fn blink(&mut self) -> bool {
        if self.quiet.is_some() || self.mark.is_null() {
            return false;
        }
        self.ticks += 1;
        if self.ticks < 6 {
            return false;
        }
        self.ticks = 0;
        self.lit = !self.lit;
        true
    }
}

impl App {
    pub fn unread_order(&self) -> Vec<usize> {
        let mut ids: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, v)| v.unread > 0 && v.watch.stale.is_none())
            .map(|(i, _)| i)
            .collect();
        ids.sort_by_key(|i| std::cmp::Reverse(self.items[*i].unread));
        ids
    }
    pub fn amount(&self, i: usize) -> String {
        let v = &self.items[i];
        if v.watch.unknown && v.unread > 0 {
            "新消息".into()
        } else if v.unread >= 100 {
            "99+".into()
        } else {
            v.unread.to_string()
        }
    }
    pub(super) unsafe fn defer_unread(&mut self) {
        self.hide_tip();
        let items: Vec<_> = self
            .items
            .iter()
            .filter(|v| v.unread > 0 && v.watch.stale.is_none())
            .map(|v| Muted {
                identity: v.c.identity(),
                known: (!v.watch.unknown).then_some(v.unread),
            })
            .collect();
        let data = &mut self.extra.alerts;
        data.quiet = (!items.is_empty()).then_some(items);
        data.ticks = 0;
        data.lit = !data.mark.is_null();
        if self.tray {
            self.notify(NIM_MODIFY);
        }
    }
    pub unsafe fn alerts(&mut self, force: bool) {
        let wake = self.extra.alerts.update_quiet(&self.items);
        let total = self
            .items
            .iter()
            // A dot is stored with a non-zero sentinel for sorting and
            // filtering. It is not evidence of a single unread message.
            .filter(|v| !v.watch.unknown && v.watch.stale.is_none())
            .map(|v| v.unread)
            .fold(0u32, u32::saturating_add);
        let unknown = self
            .items
            .iter()
            .any(|v| v.unread != 0 && v.watch.unknown && v.watch.stale.is_none());
        let rows = self.unread_order();
        let list = self.unread_list(&rows);
        if !force
            && !wake
            && self.extra.alerts.total == Some(total)
            && self.extra.alerts.unknown == unknown
            && self.extra.alerts.list == list
            // Two identically named accounts can swap counts without
            // changing the text or the total. Their avatars still differ.
            && (self.extra.fly.window.is_null() || self.extra.fly.rows == rows)
        {
            return;
        }
        self.refresh_tip(rows);
        let data = &mut self.extra.alerts;
        data.list = list;
        if force {
            data.taskbar = None
        }
        if wake {
            data.ticks = 0;
            data.lit = true;
        }
        if force || data.total != Some(total) || data.unknown != unknown {
            let old = data.mark;
            if total == 0 && !unknown {
                data.mark = null_mut();
            } else {
                let size = icon::size();
                if old.is_null()
                    || data.size != size
                    || data.total.map(|n| n.min(10)) != Some(total.min(10))
                {
                    data.mark = icon::mark(total, size);
                    data.size = size;
                }
            }
            data.unknown = unknown;
            data.lit = total > 0 || unknown;
            data.ticks = 0;
            if data.taskbar.is_none() {
                if let Ok(tb) =
                    CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
                {
                    if tb.HrInit().is_ok() {
                        data.taskbar = Some(tb)
                    }
                }
            }
            let desc = w(&match (total, unknown) {
                (0, false) => String::new(),
                (0, true) => "有新消息，数量待确认".into(),
                (n, true) => format!("已确认 {n} 条未读，另有新消息"),
                (n, false) => format!("{n} 条未读消息"),
            });
            if let Some(tb) = &data.taskbar {
                let _ = tb.SetOverlayIcon(WH(self.h), WI(data.mark), PCWSTR(desc.as_ptr()));
            }
            data.total = Some(total);
            if old != data.mark && !old.is_null() {
                DestroyIcon(old);
            }
        }
        if self.tray {
            self.notify(NIM_MODIFY);
        }
    }
    pub unsafe fn pulse(&mut self) {
        if self.tray && self.extra.alerts.blink() {
            self.notify_icon_only();
        }
    }
}

#[test]
fn confirmed_totals_do_not_count_a_dot_and_disable_clears_overlay() {
    unsafe {
        let mut app = tests::test_app();
        let (_first, mut a) = tests::spawn(242);
        let (_second, mut b) = tests::spawn(243);
        a.kind = 0;
        b.kind = 4;
        app.choose(a);
        app.choose(b);
        app.cfg["badge"] = json!(true);
        app.items[0].unread = 12;
        app.items[1].unread = 1;
        app.items[1].watch.unknown = true;
        app.alerts(false);
        let mixed = app.extra.alerts.total;
        app.items[0].unread = 0;
        app.alerts(false);
        let only_dot = (
            app.extra.alerts.total,
            app.extra.alerts.unknown,
            !app.extra.alerts.mark.is_null(),
        );
        app.action(Action::Unread);
        let cleared = (
            app.extra.alerts.total,
            app.extra.alerts.unknown,
            app.extra.alerts.mark.is_null(),
        );
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
        assert_eq!(
            (mixed, only_dot, cleared),
            (Some(12), (Some(0), true, true), (Some(0), false, true))
        );
    }
}
