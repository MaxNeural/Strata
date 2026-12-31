//! Repeat whole selections and minimize/restore operations against three
//! isolated GUI processes. Never post a command to an installed chat client.
use super::*;

unsafe fn check_layout(app: &App, owners: &[tests::Fixture], selected: usize) -> bool {
    app.selected == selected
        && app.items.len() == owners.len()
        && app.items.iter().enumerate().all(|(i, v)| {
            v.c.pid == owners[i].0.id()
                && pid(v.c.h) == v.c.pid
                && v.parked() != (i == selected)
                && exact(app, i)
                && IsHungAppWindow(v.c.h) == 0
        })
}

#[test]
#[ignore = "100 switches and 20 minimize/restore cycles against owned fixtures"]
fn cycles() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let (mut app, owners) = install();
        let mut restore_count = 0;
        let mut delayed = 0;
        let mut switch_ms = Vec::new();
        let mut min_ms = Vec::new();
        let mut ok = true;
        let gdi = GetGuiResources(GetCurrentProcess(), 0);
        let before: Vec<_> = app.items.iter().map(|v| v.c.h).collect();
        for iteration in 1..=100 {
            let index = iteration % 3;
            let start = Instant::now();
            app.action(Action::Select(index));
            app = pump(app, 48, false);
            if !check_layout(&app, &owners, index) {
                delayed += 1;
                app = pump(app, 190, false);
            }
            if !check_layout(&app, &owners, index) {
                println!("layout mismatch at switch={iteration}, selected={index}");
                ok = false;
                break;
            }
            switch_ms.push(start.elapsed().as_millis());
            if iteration % 5 == 0 {
                let start = Instant::now();
                app.action(Action::Min);
                app = pump(app, 50, false);
                let minimized = IsIconic(app.h) != 0;
                ShowWindow(app.h, SW_SHOWNOACTIVATE);
                app = pump(app, 130, false);
                let restored = IsIconic(app.h) == 0 && check_layout(&app, &owners, index);
                if !minimized || !restored {
                    println!("switch={iteration} min={minimized} restored={restored}");
                    ok = false;
                    break;
                }
                min_ms.push(start.elapsed().as_millis());
                restore_count += 1;
            }
        }
        let after = GetGuiResources(GetCurrentProcess(), 0);
        finish(app);
        let detached = before
            .iter()
            .enumerate()
            .all(|(i, h)| pid(*h) == owners[i].0.id() && GetParent(*h).is_null());
        println!("switches={} minimize_restore={} settled_after_48ms={delayed} exact_all={ok} gdi_warm={gdi} gdi_end={after} independent={detached} max_switch_with_wait_ms={:?} max_cycle_with_wait_ms={:?}",switch_ms.len(),restore_count,switch_ms.iter().max(),min_ms.iter().max());
        assert!(ok && detached && switch_ms.len() == 100 && restore_count == 20);
    }
}

// One real worker and three isolated fixture processes. The child deliberately
// calls back into the host before completing its size request. No stale size
// may run after a switch, a release or a detach.
#[test]
#[ignore = "slow child, bounded handoff and cancellation on release"]
fn resize_lifecycle() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let (mut app, owners) = install();
        let mut clean = 0;
        for (i, owner) in owners.iter().enumerate() {
            app.action(Action::Select(i));
            app = pump(app, 210, false);
            let client = app.items[i].c.h;
            assert_eq!(owner.0.id(), pid(client));
            let mut r: RECT = zeroed();
            GetClientRect(app.h, &mut r);
            r.top = chrome::frame_top(app.items[i].c.kind, app.dpi());
            r.left = app.side() * app.dpi() / 96;
            let delay = [280, 90, 410][i];
            let active = windows_sys::core::w!("Strata.Fixture.InResize");
            let count = windows_sys::core::w!("Strata.Fixture.Sizes");
            let before = GetPropW(client, count) as usize;
            assert_ne!(
                SetPropW(
                    client,
                    windows_sys::core::w!("Strata.Fixture.SlowResize"),
                    delay as HANDLE
                ),
                0
            );
            r.right -= 60;
            let start = Instant::now();
            app.items[i].live_size(r);
            let sent = start.elapsed();
            while GetPropW(client, active).is_null() && start.elapsed() < Duration::from_secs(2) {
                let mut msg = zeroed();
                PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE);
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(
                !GetPropW(client, active).is_null(),
                "child should still be handling the request"
            );
            let burst = if i == 2 { 0 } else { 14 };
            for _ in 0..burst {
                r.right += 2;
                app.items[i].live_size(r);
            }
            let t = Instant::now();
            match i {
                0 => app.place_windows(false, true),
                1 => app.action(Action::Select(2)),
                _ => {
                    // A non-responsive operation prevents detaching until
                    // its last in-flight resize has completed.
                    assert!(!app.items[i].restore());
                    assert_eq!(GetParent(client), app.items[i].frame);
                }
            }
            let stop = t.elapsed().as_millis();
            if i == 0 {
                assert!(
                    stop < 180 && !GetPropW(client, active).is_null(),
                    "the release must return before the child"
                );
            }
            app = pump(app, if i == 2 { 630 } else { 480 }, false);
            let sizes = GetPropW(client, count) as usize - before;
            let settled = exact(&app, i)
                && GetPropW(client, active).is_null()
                && !app.items[i].resizing()
                && sizes <= (burst / 2 + 3);
            println!("resize_case={i} child_delay_ms={delay} submit_us={} end_ms={stop} burst={burst} child_sizes={sizes} settled={settled}",sent.as_micros());
            assert!(settled && sent.as_millis() < delay as u128);
            clean += 1;
        }
        let children: Vec<_> = app.items.iter().map(|c| c.c.h).collect();
        finish(app);
        let rects: Vec<_> = children.iter().map(|&h| rect_of(h)).collect();
        std::thread::sleep(Duration::from_millis(350));
        assert!(children
            .iter()
            .enumerate()
            .all(|(i, &h)| GetParent(h).is_null()
                && pid(h) == owners[i].0.id()
                && rect_of(h) == rects[i]));
        println!("resize_workers_stopped={clean} independent=true late_size=false");
    }
}
