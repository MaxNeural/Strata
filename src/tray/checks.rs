use super::*;

#[test]
fn card_aligned_with_taskbar_and_scaled_hits() {
    for dpi in [96, 120, 144, 168, 192, 240, 288] {
        let mut f = Flyout {
            dpi,
            rows: vec![0],
            work: RECT {
                left: -2400,
                top: -120,
                right: 0,
                bottom: 1200,
            },
            anchor: RECT {
                left: -360,
                top: 1200,
                right: -300,
                bottom: 1260,
            },
            ..Default::default()
        };
        let (x, y) = f.place();
        let (w, h) = f.size();
        if dpi == 192 {
            assert_eq!((w, h), (486, 210));
        }
        assert!(x >= -2400 && x + w <= 0);
        assert_eq!(y + h, 1200);
        assert_eq!(f.hit(w / 2, f.px(58) - 1), Some(Hit::Row(0)));
        assert_eq!(f.hit(f.px(191), f.px(58)), None);
        assert_eq!(f.hit(f.px(191), f.px(59)), Some(Hit::Later));
        assert_eq!(f.hit(f.px(20), f.px(85)), None);
        assert_eq!(f.hit(f.px(200), h), None);
        assert_eq!(f.hit(-1, 2), None);
        f.rows = (0..50).collect();
        f.anchor = RECT {
            left: -30,
            top: -180,
            right: 0,
            bottom: -120,
        };
        f.offset = 100;
        let (x, y) = f.place();
        assert_eq!((x + w, y), (0, -120));
        assert!(y + f.size().1 <= 1200 && f.cap <= 12);
        assert_eq!(f.offset, 50 - f.cap);
        for row in 0..f.cap {
            for y in [
                f.px(ROW * row as i32).max(f.px(1)),
                f.px(ROW * (row as i32 + 1)) - 1,
            ] {
                assert_eq!(f.hit(w / 2, y), Some(Hit::Row(row + f.offset)));
            }
        }
    }
}

#[test]
fn reorder_while_pressed_does_not_route_to_the_wrong_client() {
    unsafe {
        let mut app = tests::test_app();
        let (_a, mut a) = tests::spawn(249);
        let (_b, mut b) = tests::spawn(250);
        a.kind = 0;
        b.kind = 4;
        app.choose(a);
        app.choose(b);
        let selected = app.selected;
        for k in &app.extra.keys {
            app.cfg["notes"][k]["name"] = json!("工作");
        }
        app.items[0].unread = 3;
        app.items[1].unread = 1;
        let old_tip = app.unread_list(&app.unread_order());
        app.alerts(false);
        let window = CreateWindowExW(
            WS_EX_NOACTIVATE,
            w("STATIC").as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            243,
            163,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        app.extra.fly = Flyout {
            window,
            rows: vec![0, 1],
            cap: 2,
            work: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            },
            anchor: RECT {
                left: 960,
                top: 1040,
                right: 1000,
                bottom: 1080,
            },
            ..Default::default()
        };
        let mut msg: MSG = zeroed();
        msg.hwnd = window;
        msg.lParam = (25 << 16) | 120;
        msg.message = WM_LBUTTONDOWN;
        assert!(app.fly_click(&msg));
        app.items[1].unread = 3;
        app.items[0].unread = 1;
        assert_eq!(old_tip, app.unread_list(&app.unread_order()));
        app.alerts(false);
        assert_eq!(app.extra.fly.rows, [1, 0]);
        msg.message = WM_LBUTTONUP;
        assert!(app.fly_click(&msg));
        assert_eq!(app.extra.fly.window, window);
        assert_eq!(app.selected, selected);
        assert_eq!(IsWindowVisible(app.h), 0);
        app.items[1].unread = 0;
        app.alerts(false);
        assert_eq!(app.extra.fly.size(), (243, 105));
        assert_eq!(app.extra.fly.rows, [0]);
        app.items[0].unread = 0;
        app.alerts(false);
        assert!(app.extra.fly.window.is_null());
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
    }
}
