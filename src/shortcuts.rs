use super::*;
use std::collections::HashMap;

#[derive(Default)]
pub struct Bindings(pub HashMap<String, u32>);
pub fn code(v: &Value) -> u32 {
    match v.as_u64().unwrap_or(0) {
        1 => 0x346,
        2 => 0x351,
        n if (256..4096).contains(&n) && !matches!(n&255,0|8|16..=18|27|46|91|92|160..=165|255) => {
            n as u32
        }
        _ => 0,
    }
}
pub fn label(n: u32) -> String {
    if n == 0 {
        return "未设置".into();
    }
    let mut out = String::new();
    for (mask, text) in [
        (MOD_CONTROL, "Ctrl"),
        (MOD_ALT, "Alt"),
        (MOD_SHIFT, "Shift"),
        (MOD_WIN, "Win"),
    ] {
        if n >> 8 & mask != 0 {
            out.push_str(text);
            out.push('+')
        }
    }
    let k = n & 255;
    match k {
        112..=135 => out.push_str(&format!("F{}", k - 111)),
        48..=57 | 65..=90 => out.push(k as u8 as char),
        _ => unsafe {
            let mut buf = [0u16; 64];
            let len = GetKeyNameTextW(
                (MapVirtualKeyW(k, MAPVK_VK_TO_VSC) << 16) as _,
                buf.as_mut_ptr(),
                64,
            );
            if len > 0 {
                out.push_str(&String::from_utf16_lossy(&buf[..len as usize]))
            } else {
                out.push_str(&format!("VK{k}"))
            }
        },
    }
    out
}
#[derive(PartialEq, Eq, Debug)]
enum Target {
    Hide,
    Show,
    Account(usize),
    Ignore,
}
fn decide(global: bool, account: Option<usize>, selected: usize, page: u8, front: bool) -> Target {
    if global {
        return if front { Target::Hide } else { Target::Show };
    }
    match account {
        None => Target::Ignore,
        Some(i) if i == selected && page == 0 && front => Target::Hide,
        Some(i) => Target::Account(i),
    }
}
impl App {
    pub unsafe fn release_key(&mut self, id: &str) {
        if let Some(k) = self.extra.bindings.0.remove(id) {
            UnregisterHotKey(self.h, 0x1000 + k as i32);
        }
    }
    pub fn conflict(&self, id: &str, k: u32) -> bool {
        k != 0
            && ((!id.is_empty() && code(&self.cfg["hotkey"]) == k)
                || self.cfg["notes"].as_object().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|(key, v)| key != id && code(&v["key"]) == k)
                }))
    }
    pub(crate) unsafe fn try_shortcut(&mut self, id: &str, k: u32) -> bool {
        if self.conflict(id, k) {
            self.status = "与其他账号或显示快捷键冲突".into();
            return false;
        }
        if self.extra.bindings.0.get(id) == Some(&k) {
            return true;
        }
        if k != 0
            && RegisterHotKey(self.h, 0x1000 + k as i32, (k >> 8) | MOD_NOREPEAT, k & 255) == 0
        {
            let err = GetLastError();
            self.status = format!("{} 注册失败（{err}），请更换组合键", label(k));
            return false;
        }
        true
    }
    pub(crate) unsafe fn finish_shortcut(&mut self, id: &str, k: u32) {
        if self.extra.bindings.0.get(id) == Some(&k) {
            return;
        }
        self.release_key(id);
        if k != 0 {
            self.extra.bindings.0.insert(id.into(), k);
        }
    }
    pub unsafe fn bind(&mut self, id: &str, k: u32) -> bool {
        if !self.try_shortcut(id, k) {
            return false;
        }
        self.finish_shortcut(id, k);
        true
    }
    pub unsafe fn record_key(&mut self, k: u32) {
        self.status.clear();
        self.extra.record = false;
        if self.page == 5 {
            if self.conflict(&self.extra.keys[self.extra.index], k) {
                self.status = "与其他账号或显示快捷键冲突".into()
            } else {
                self.extra.note["key"] = json!(k)
            }
        } else if self.page == 2 {
            self.stage_key(k);
        } else if self.bind("", k) {
            let old = self.cfg.clone();
            self.cfg["hotkey"] = json!(k);
            if !self.persist() {
                self.cfg = old;
                self.bind("", code(&self.cfg["hotkey"]));
                self.status = "设置保存失败，已撤销更改".into();
            }
        }
        self.refresh()
    }
    pub unsafe fn summon(&mut self, number: usize) {
        if self.extra.record
            && self
                .extra
                .bindings
                .0
                .values()
                .any(|v| number == 0x1000 + *v as usize)
        {
            self.record_key((number - 0x1000) as u32);
            return;
        }
        let Some((id, _)) = self
            .extra
            .bindings
            .0
            .iter()
            .find(|(_, v)| **v as usize + 0x1000 == number)
        else {
            return;
        };
        let target = self.extra.keys.iter().position(|v| v == id);
        let front = GetForegroundWindow() == self.h
            && IsWindowVisible(self.h) != 0
            && IsIconic(self.h) == 0;
        match decide(id.is_empty(), target, self.selected, self.page, front) {
            Target::Hide => self.action(Action::Tray),
            Target::Show => {
                self.show();
                self.layout(true)
            }
            Target::Account(i) => {
                if !self.items[i].c.valid() || GetParent(self.items[i].c.h) != self.items[i].frame {
                    self.prune();
                    return;
                }
                self.show();
                self.scroll = i;
                self.action(Action::Select(i));
            }
            Target::Ignore => {}
        }
    }
    pub fn account_shortcut(&self, i: usize) -> u32 {
        code(&self.cfg["notes"][&self.extra.keys[i]]["key"])
    }
    pub fn hot_label(&self) -> String {
        if self.extra.record {
            return "请按组合键…".into();
        }
        label(if self.page == 5 {
            code(&self.extra.note["key"])
        } else {
            code(self.preference("hotkey"))
        })
    }
}
#[test]
fn legacy_combos() {
    assert_eq!(label(code(&json!(1))), "Ctrl+Alt+F");
    assert_eq!(label(0xc74), "Shift+Win+F5");
    assert_eq!(code(&json!(-2)), 0);
}

#[test]
fn account_hotkey_states() {
    use Target::*;
    assert_eq!(decide(false, Some(0), 0, 0, true), Hide);
    assert_eq!(decide(false, Some(0), 0, 0, false), Account(0));
    assert_eq!(decide(false, Some(1), 0, 0, true), Account(1));
    assert_eq!(decide(false, Some(1), 1, 2, true), Account(1));
    assert_eq!(decide(false, None, 1, 0, false), Ignore);
    assert_eq!(decide(true, None, 1, 2, true), Hide);
    assert_eq!(decide(true, None, 1, 2, false), Show);
}
#[test]
fn reject_reserved() {
    for vk in [
        0, 8, 16, 17, 18, 27, 46, 91, 92, 160, 161, 162, 163, 164, 165, 255,
    ] {
        assert_eq!(code(&json!(0x300 + vk)), 0)
    }
    for k in [20, 65, 255, 0x1001, 0x1fff] {
        assert_eq!(code(&json!(k)), 0)
    }
}
