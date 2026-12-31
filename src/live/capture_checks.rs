//! Regression tests use only two owned child processes. Never send a
//! diagnostic message to a real client or store the source image.
use super::*;

// Use the real dispatch loop, including timer 3. Timer 77 only signals
// the end of a measurement; it never schedules an observation.
unsafe fn pump(app: Box<App>, millis: u32) -> (Box<App>, usize) {
    let h = app.h;
    let begin = Instant::now();
    let mut replies = 0;
    let mut first = None;
    let mut wakes = 0;
    assert_ne!(SetTimer(h, 77, millis, None), 0);
    let mut app = dispatch_messages(app, |msg| {
        if msg.hwnd == h && msg.message == BADGE {
            first.get_or_insert_with(|| begin.elapsed().as_millis());
            replies += 1;
        }
        if msg.hwnd == h && msg.message == WM_TIMER {
            if msg.wParam == 77 {
                return false;
            }
            if msg.wParam == 3 {
                wakes += 1;
            }
        }
        true
    });
    KillTimer(app.h, 77);
    app.arm_badges();
    println!(
        "cadence_ms={millis} timer_wakes={wakes} worker_wakes={replies} first_worker_ms={first:?}"
    );
    (app, wakes)
}

#[test]
#[ignore = "real scheduler and worker lifetimes on an owned window"]
fn idle_and_toggle() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let mut app = make_host(true);
        app.path =
            std::env::temp_dir().join(format!("strata-cadence-{}.json", GetCurrentProcessId()));
        app.cfg["combine_tray"] = json!(false);
        app.arm_badges();
        assert!(app.extra.observer_timer.is_none());
        let (child, mut c) = tests::spawn(201);
        let h = c.h;
        assert_eq!(pid(h), child.0.id());
        c.kind = 0;
        app.choose(c);
        let key = app.extra.keys[0].clone();
        app.cfg["notes"][key]["mode"] = json!(1);
        app.items[0].watch.check_badges_only();
        app.layout(false);
        let (mut app, warm) = pump(app, 2200);
        assert_eq!(app.items[0].unread, 6);
        (app, _) = pump(app, 3600);
        let (mut app, idle) = pump(app, 2200);
        let samples = app.items[0].watch.samples.len();
        assert_eq!(app.items[0].unread, 6);
        assert!(
            warm > 0 && idle > 0 && idle < warm,
            "warm={warm} idle={idle}"
        );
        let gdi = || GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS);
        app.action(Action::Unread);
        assert!(!app.on("badge") && app.extra.observer_timer.is_none());
        assert_eq!(pid(h), child.0.id());
        assert_eq!(SendMessageW(h, tests::CHANGE_BADGE, 109, 0), 1);
        let (mut app, disabled) = pump(app, 800);
        assert_eq!(disabled, 0);
        assert_eq!(app.items[0].watch.samples.len(), samples);
        assert_eq!(app.items[0].unread, 0);
        let before = gdi();
        for _ in 0..32 {
            app.action(Action::Unread);
            app.poll_clients();
            app.action(Action::Unread);
            assert!(app.extra.observer_timer.is_none());
        }
        (app, _) = pump(app, 450);
        let after = gdi();
        assert_eq!(app.items[0].watch.samples.len(), samples);
        assert_eq!(app.items[0].unread, 0);
        assert!(after <= before + 2, "before={before} after={after}");
        app.action(Action::Unread);
        let (mut app, restarted) = pump(app, 550);
        assert!(app.items[0].watch.reliable());
        assert_eq!(app.items[0].unread, 9);
        assert!(app.restore_all());
        app.layout(false);
        assert!(app.extra.observer_timer.is_none());
        let (mut app, empty) = pump(app, 500);
        assert_eq!(empty, 0);
        println!("warm_wakes_2200ms={warm} idle_wakes_2200ms={idle} disabled_wakes_800ms={disabled} toggles=32 gdi_before={before} gdi_after={after} restarted_wakes_550ms={restarted} restored_count=9 empty_wakes_500ms={empty}");
        app.cleanup();
        DestroyWindow(app.h);
        DestroyIcon(app.icon);
        let _ = fs::remove_file(&app.path);
    }
}

#[test]
#[ignore = "bounded native GDI stress test on two owned windows"]
fn bounded_copies() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let mut app = make_host(true);
        let mut ownership = vec![];
        for i in 0..2 {
            let (child, mut c) = tests::spawn(201 + i);
            assert_eq!(pid(c.h), child.0.id());
            c.kind = 0;
            app.choose(c);
            ownership.push(child);
        }
        assert_eq!(app.items.len(), 2);
        app.layout(false);
        let prop = w("Strata.Fixture.PrintCount");
        let calls = |h| GetPropW(h, prop.as_ptr()) as usize;
        let gdi = || GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS);
        let mut shown = 0;
        for v in &app.items {
            let h = v.c.h;
            let active = GetAncestor(h, GA_ROOT) == app.h;
            shown += usize::from(active);
            assert!(ownership.iter().any(|c| c.0.id() == pid(h)));
            assert_eq!(SendMessageW(h, tests::CHANGE_BADGE, 0, 0), 1);
            let prints = calls(h);
            let before = gdi();
            let mut sampler = badge::Sampler::default();
            let sample = |s: &mut badge::Sampler, avatar| {
                s.read(h, 0, None, avatar, Default::default(), true)
                    .and_then(|obs| obs.count)
            };
            assert_eq!(sample(&mut sampler, false), Some(6));
            let warm = gdi();
            let start = Instant::now();
            let mut peak = warm;
            let count = 2048;
            for i in 0..count {
                let value = (i / 64) % 2;
                if i % 64 == 0 {
                    assert_eq!(SendMessageW(h, tests::CHANGE_BADGE, 2 * value, 0), 1);
                }
                assert_eq!(
                    sample(&mut sampler, i % 257 == 0),
                    Some(if value == 0 { 6 } else { 0 }),
                    "active={active} i={i}"
                );
                if i % 32 == 0 {
                    peak = peak.max(gdi());
                }
            }
            drop(sampler);
            let after = gdi();
            println!("active={active} copies={count} elapsed_ms={} print_requests={} gdi_before={before} warm={warm} peak={peak} after_drop={after}",start.elapsed().as_millis(),calls(h)-prints);
            assert_eq!(calls(h), prints);
            assert!(before > 0 && warm > before && warm <= before + 2);
            assert_eq!(peak, warm);
            assert_eq!(after, before);
        }
        assert_eq!(shown, 1);
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
        DestroyIcon(app.icon);
    }
}
