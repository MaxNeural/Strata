use super::*;

// This exercises the same mouse routing as the real nonactivating window,
// without moving the pointer, touching another process's tray or reading a chat.
#[test]
fn later_preserves_counts_during_refresh_and_rearms_per_account() {
    unsafe {
        let mut app = tests::test_app();
        let (_a, mut a) = tests::spawn(245);
        let (_b, mut b) = tests::spawn(246);
        a.kind = 0;
        b.kind = 0;
        app.choose(a);
        app.choose(b);
        app.cfg["badge"] = json!(true);
        app.items[0].unread = 3;
        app.items[1].unread = 1;
        app.alerts(false);
        let selected = app.selected;
        let h = CreateWindowExW(
            WS_EX_NOACTIVATE,
            w("STATIC").as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            486,
            326,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!h.is_null());
        app.extra.fly.window = h;
        app.extra.fly.dpi = 192;
        app.extra.fly.cap = 2;
        app.extra.fly.rows = app.unread_order();
        let mut msg: MSG = zeroed();
        msg.hwnd = h;
        msg.lParam = (278 << 16) | 385;
        msg.message = WM_LBUTTONDOWN;
        assert!(app.fly_click(&msg));
        app.extra.alerts.lit = false;
        msg.message = WM_LBUTTONUP;
        assert!(app.fly_click(&msg));
        assert!(app.extra.fly.window.is_null());
        assert_eq!(IsWindow(h), 0);
        assert_eq!(
            (app.selected, app.items[0].unread, app.items[1].unread),
            (selected, 3, 1)
        );
        assert!(app.extra.alerts.quiet.is_some() && app.extra.alerts.lit);
        for _ in 0..30 {
            assert!(!app.extra.alerts.blink());
        }
        assert_eq!(app.unread_order(), [0, 1]);
        let key = app.extra.keys[0].clone();
        app.cfg["notes"][key]["name"] = json!("工作微信");
        app.alerts(true);
        assert!(app.extra.alerts.quiet.is_some() && app.extra.alerts.lit);
        app.items[0].unread = 2;
        app.alerts(false);
        assert!(app.extra.alerts.quiet.is_some());
        // The total remains three. Only the second account gained a message.
        app.items[0].unread = 1;
        app.items[1].unread = 2;
        app.alerts(false);
        assert!(app.extra.alerts.quiet.is_none() && app.extra.alerts.lit);
        assert_eq!(app.extra.alerts.total, Some(3));
        assert!((0..6).any(|_| app.extra.alerts.blink()));
        assert!(!app.extra.alerts.lit);
        app.defer_unread();
        app.items[0].unread = 0;
        app.items[1].unread = 0;
        app.alerts(false);
        assert!(app.extra.alerts.quiet.is_none() && app.extra.alerts.mark.is_null());
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn quiet_survives_temporary_uncertainty_but_new_accounts_wake() {
    unsafe {
        let mut app = tests::test_app();
        let (_a, mut a) = tests::spawn(247);
        let (_b, mut b) = tests::spawn(248);
        a.kind = 4;
        b.kind = 3;
        app.choose(a);
        app.choose(b);
        app.items[0].unread = 1;
        app.items[0].watch.unknown = true;
        app.alerts(false);
        app.defer_unread();
        app.items[0].watch.stale = Some((1, true));
        app.alerts(false);
        let selected = app.selected;
        app.unread_target(0);
        assert_eq!(app.selected, selected);
        assert_eq!(IsWindowVisible(app.h), 0);
        assert!(app.unread_order().is_empty());
        assert!(app.extra.alerts.mark.is_null() && !app.extra.alerts.unknown);
        app.items[0].unread = 0;
        app.alerts(false);
        assert!(app.extra.alerts.quiet.is_some());
        app.items[0].watch.stale = None;
        app.items[0].watch.unknown = false;
        app.items[0].unread = 7;
        app.alerts(false);
        assert!(app.extra.alerts.quiet.is_some() && app.extra.alerts.lit);
        app.items[1].watch.unknown = true;
        app.items[1].unread = 1;
        app.alerts(false);
        assert!(app.extra.alerts.quiet.is_none());
        assert_eq!(app.extra.alerts.total, Some(7));
        app.defer_unread();
        app.items[0].unread = 42;
        app.alerts(false);
        let icon = app.extra.alerts.mark;
        assert!(!icon.is_null());
        app.items[0].unread = 120;
        app.alerts(false);
        assert_eq!(
            app.extra.alerts.mark, icon,
            "9+ should reuse its native icon"
        );
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
    }
}
