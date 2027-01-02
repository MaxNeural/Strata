//! The settings sheet edits sparse overrides, never a snapshot of the whole
//! configuration. Account identity/order may change while the sheet is open.
use super::*;

impl App {
    pub(crate) fn preference(&self, key: &str) -> &Value {
        if self.page == 2 {
            if let Some(v) = self.extra.pending_settings.get(key) {
                return v;
            }
        }
        &self.cfg[key]
    }

    pub(crate) fn preference_flag(&self, key: &str) -> bool {
        self.preference(key)
            .as_bool()
            .unwrap_or_else(|| self.on(key))
    }

    pub(crate) fn stage_key(&mut self, key: u32) {
        if self.conflict("", key) {
            self.status = "与账号快捷键冲突，请更换组合键".into();
            return;
        }
        if shortcuts::code(&self.cfg["hotkey"]) == key {
            self.extra.pending_settings.remove("hotkey");
        } else {
            self.extra.pending_settings.insert("hotkey", json!(key));
        }
    }

    pub(crate) fn stage_preference(&mut self, a: Action) -> bool {
        use Action::*;
        let key = match a {
            Theme(mode) => {
                if mode > 2 {
                    return true;
                }
                if theme::mode(&self.cfg["theme"]) == mode {
                    self.extra.pending_settings.remove("theme");
                } else {
                    self.extra.pending_settings.insert("theme", json!(mode));
                }
                return true;
            }
            Collapse => "compact",
            Auto => "auto",
            Startup => "startup",
            Guard => "guard",
            Unread => "badge",
            HideClose => "hide",
            CombineTray => "combine_tray",
            Updates if releases::configured() => "updates",
            _ => return false,
        };
        let enabled = !self.preference_flag(key);
        if enabled == self.on(key) {
            self.extra.pending_settings.remove(key);
        } else {
            self.extra.pending_settings.insert(key, json!(enabled));
        }
        true
    }

    // Keep the previous global shortcut registered until all the fallible
    // steps have completed. A failed save leaves the draft available to edit.
    pub(crate) unsafe fn save_preferences(
        &mut self,
        set_startup: impl FnOnce(bool) -> bool,
    ) -> bool {
        if self.extra.pending_settings.is_empty() {
            return true;
        }
        let hot = self
            .extra
            .pending_settings
            .get("hotkey")
            .map(shortcuts::code);
        let reserved = if let Some(key) = hot {
            if !self.try_shortcut("", key) {
                return false;
            }
            key != 0 && self.extra.bindings.0.get("") != Some(&key)
        } else {
            false
        };
        let previous = self.cfg.clone();
        for (key, value) in &self.extra.pending_settings {
            self.cfg[*key] = value.clone();
        }
        let saved = self.persist();
        let startup_ok = saved
            && (!self.extra.pending_settings.contains_key("startup")
                || set_startup(self.on("startup")));
        if !startup_ok {
            self.cfg = previous;
            if reserved {
                UnregisterHotKey(self.h, 0x1000 + hot.unwrap() as i32);
            }
            self.status = if !saved {
                "保存失败，请检查设置目录权限".into()
            } else if self.persist() {
                "无法更改开机启动项，已撤销本次修改".into()
            } else {
                "开机启动项设置失败，请核对本地配置".into()
            };
            return false;
        }
        if let Some(k) = hot {
            self.finish_shortcut("", k);
        }
        let changed = std::mem::take(&mut self.extra.pending_settings);
        if changed.contains_key("badge") {
            self.reset_alerts();
        }
        if changed.contains_key("combine_tray") {
            self.sync_tray_icons(true);
        }
        if changed.contains_key("updates") {
            self.extra.updates.toggle_auto(self.on("updates"));
        }
        true
    }

    pub(crate) unsafe fn reset_alerts(&mut self) {
        for v in &mut self.items {
            v.unread = 0;
            v.watch.reset_badge();
        }
        self.extra.filter = false;
        self.hide_tip();
        self.alerts(false);
    }

    pub(crate) unsafe fn leave_preferences(&mut self, a: Action) -> bool {
        if self.extra.pending_settings.is_empty() {
            return true;
        }
        if a == Action::Back {
            self.extra.pending_settings.clear();
            return true;
        }
        if matches!(a, Action::Manage | Action::LocalUpdate | Action::Check) {
            let answer = MessageBoxW(
                self.h,
                w("是否先保存刚才修改的设置？").as_ptr(),
                w("Strata").as_ptr(),
                MB_YESNOCANCEL | MB_ICONQUESTION,
            );
            match answer {
                IDNO => {
                    self.extra.pending_settings.clear();
                    return true;
                }
                IDYES => {}
                _ => return false,
            }
        } else if a != Action::SaveSettings {
            return true;
        }
        self.save_preferences(|enabled| config::set_startup(enabled))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::test_app;
    #[test]
    fn theme_preview_survives_system_changes_and_cancel_uses_latest_system() {
        unsafe {
            let mut app = test_app();
            app.extra.windows_theme = theme::Windows::Light;
            app.page = 2;
            assert!(!app.dark());
            assert!(app.stage_preference(Action::Theme(0)));
            assert!(app.extra.pending_settings.is_empty());
            assert!(app.stage_preference(Action::Theme(1)));
            app.extra.windows_theme = theme::Windows::Dark;
            assert!(!app.dark() && app.cfg["theme"].is_null());
            assert!(app.leave_preferences(Action::Back));
            assert!(app.dark() && app.extra.pending_settings.is_empty());
            app.cfg["theme"] = json!(1);
            assert!(app.stage_preference(Action::Theme(0)));
            assert!(app.dark());
            assert!(app.stage_preference(Action::Theme(1)));
            assert!(!app.dark() && app.extra.pending_settings.is_empty());
            app.cleanup();
            DestroyWindow(app.h);
        }
    }
    #[test]
    fn global_conflict_failed_startup_and_success_keep_account_preferences() {
        unsafe {
            let mut app = test_app();
            app.cfg = json!({"badge":true,"startup":false,"theme":1,"auto":true,
            "order":["4-1","0-1"],"notes":{"0-1":{"name":"工作","key":846,"mode":1,"color":3}}});
            let mods = MOD_CONTROL | MOD_ALT | MOD_SHIFT;
            let mut avail = (0x7c..=0x87).rev();
            let vk1 = avail
                .find(|v| app.bind("", mods * 256 + v))
                .expect("first available shortcut");
            let old_key = mods * 256 + vk1;
            app.cfg["hotkey"] = json!(old_key);
            assert!(app.persist());
            let original = app.cfg.clone();
            let vk2 = avail
                .find(|v| RegisterHotKey(app.h, 900, mods, *v) != 0)
                .expect("second available shortcut");
            let new_key = mods * 256 + vk2;
            app.action(Action::Settings);
            app.action(Action::Theme(2));
            app.action(Action::Startup);
            app.record_key(new_key);
            assert!(
                !app.save_preferences(|_| panic!("registration conflict must stop before startup"))
            );
            assert_eq!(app.extra.bindings.0.get(""), Some(&old_key));
            assert_eq!(app.cfg, original);
            assert_ne!(UnregisterHotKey(app.h, 900), 0);
            assert!(!app.save_preferences(|enable| {
                assert!(enable);
                false
            }));
            assert_eq!(app.cfg, original);
            assert_eq!(app.extra.bindings.0.get(""), Some(&old_key));
            let current: Value = serde_json::from_slice(&fs::read(&app.path).unwrap()).unwrap();
            assert_eq!(current, original);
            assert_ne!(RegisterHotKey(app.h, 900, mods, vk2), 0);
            assert_ne!(UnregisterHotKey(app.h, 900), 0);
            // Revert the staged startup toggle. The real Run key is never touched.
            app.action(Action::Startup);
            app.action(Action::Unread);
            app.cfg["notes"]["0-1"]["name"] = json!("改名");
            app.action(Action::SaveSettings);
            assert_eq!(app.page, 0, "{}", app.status);
            assert!(app.extra.pending_settings.is_empty());
            assert_eq!(app.extra.bindings.0.get(""), Some(&new_key));
            assert_ne!(RegisterHotKey(app.h, 900, mods, vk1), 0);
            UnregisterHotKey(app.h, 900);
            let after: Value = serde_json::from_slice(&fs::read(&app.path).unwrap()).unwrap();
            assert_eq!(after["theme"], 2);
            assert_eq!(after["hotkey"], new_key);
            assert_eq!(after["badge"], false);
            assert_eq!(after["startup"], false);
            assert_eq!(after["notes"]["0-1"]["name"], "改名");
            assert_eq!(after["order"], original["order"]);
            app.release_key("");
            app.cleanup();
            DestroyWindow(app.h);
        }
    }
    #[test]
    fn failed_persist_leaves_live_settings_and_preserves_the_draft() {
        unsafe {
            let mut app = test_app();
            let path = std::mem::take(&mut app.path);
            app.cfg["badge"] = json!(true);
            app.action(Action::Settings);
            app.action(Action::Unread);
            assert!(!app.save_preferences(|_| panic!("startup must not be written")));
            assert!(app.on("badge") && !app.preference_flag("badge"));
            assert_eq!(app.page, 2);
            app.path = path;
            app.action(Action::Back);
            assert!(app.on("badge"));
            app.cleanup();
            DestroyWindow(app.h);
        }
    }
}
