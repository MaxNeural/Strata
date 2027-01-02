//! Compare both paths in this same process. Render only Strata's own shell
//! around synthetic client HWNDs. The RGB buffers never leave memory.
use super::*;

fn hitboxes(app: &App) -> Vec<(Action, [i32; 4])> {
    app.hits
        .iter()
        .map(|(r, a)| (*a, [r.left, r.top, r.right, r.bottom]))
        .collect()
}

fn stat(values: &mut [u128], label: &str) {
    values.sort_unstable();
    let n = values.len();
    println!(
        "redraw={label} count={n} p50_us={} p95_us={} max_us={} over16ms={} over50ms={}",
        values[n / 2],
        values[(n * 95).div_ceil(100) - 1],
        values[n - 1],
        values.iter().filter(|&&t| t > 16667).count(),
        values.iter().filter(|&&t| t > 50000).count()
    );
}

#[test]
#[ignore = "side-by-side in-memory comparison on synthetic fixtures only"]
fn paint_budget() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let (mut app, owners) = install();
        let mut r: RECT = zeroed();
        GetClientRect(app.h, &mut r);
        let w = r.right as usize;
        println!(
            "shell={}x{} dpi={} synthetic=true",
            r.right,
            r.bottom,
            app.dpi()
        );
        assert!(
            owners.len() == 3
                && owners
                    .iter()
                    .zip(&app.items)
                    .all(|(o, v)| o.0.id() == v.c.pid)
        );
        let mut ok = true;
        let mut comparisons = 0;
        let mut maximum = 0;
        // Change only the renderer's test input. Do not alter Windows'
        // DPI, user settings, or the separate fixture windows.
        for index in [1, 2, 0] {
            app.selected = index;
            app.layout(false);
            app = pump(app, 105, false);
            let profile = app.caption_profile();
            for dpi in [96, 120, 144, 168, 192] {
                let mut equal = true;
                for compact in [false, true] {
                    app.cfg["compact"] = json!(compact);
                    for dark in [false, true] {
                        app.cfg["theme"] = json!(if dark { 2 } else { 1 });
                        app.extra.motion.fixture_dpi = Some(dpi);
                        app.items[index].chrome.fixture_surface(dark);
                        app.hover = Some(Action::Close);
                        app.extra.motion.full_canvas = true;
                        app.paint();
                        let legacy = app.extra.motion.test_pixels();
                        let controls = hitboxes(&app);
                        if !dark {
                            app.extra.motion.test_resize_damage();
                        }
                        app.extra.motion.full_canvas = false;
                        app.paint();
                        let split = app.extra.motion.test_pixels();
                        if !dark {
                            app.extra.motion.test_resize_damage();
                            println!("profile={profile:?} partial_resize_dpi={dpi} compact={compact} changes=5 exact=true");
                        }
                        let mut same = legacy == split
                            && controls == hitboxes(&app)
                            && app.extra.motion.test_footprint().unwrap().0;
                        if !same {
                            let mismatch = legacy
                                .iter()
                                .zip(&split)
                                .position(|(a, b)| a != b)
                                .map(|i| (i % w, i / w, legacy[i], split[i]));
                            println!("layout diff profile={profile:?} dpi={dpi} compact={compact} dark={dark} first={mismatch:?}");
                        }
                        app.hover = Some(Action::Select(2));
                        app.paint();
                        app.hover = Some(Action::Select(1));
                        app.paint_badges();
                        let partial = app.extra.motion.test_pixels();
                        app.extra.motion.full_canvas = true;
                        app.paint();
                        same &= partial == app.extra.motion.test_pixels();
                        equal &= same;
                        app.extra.motion.fixture_dpi = None;
                        app.extra.motion.full_canvas = false;
                        app = pump(app, 12, false);
                    }
                }
                println!(
                    "profile={profile:?} renderer_dpi={dpi} cases=4 exact_rgb_hits_hover={equal}"
                );
                ok &= equal;
            }
            app.items[index].chrome = chrome::Cache::new(profile);
        }
        for compact in [false, true] {
            app.cfg["compact"] = json!(compact);
            app.layout(false);
            app = pump(app, 250, false);
            for dark in [false, true] {
                app.cfg["theme"] = json!(if dark { 2 } else { 1 });
                for over in [
                    None,
                    Some(Action::Select(1)),
                    Some(Action::Close),
                    Some(Action::Max),
                    Some(Action::Min),
                ] {
                    app.hover = over;
                    app.extra.motion.full_canvas = true;
                    app.paint();
                    let (legacy, stored, canvas) = app.extra.motion.test_footprint().unwrap();
                    assert!(!legacy && canvas > 0);
                    let first = app.extra.motion.test_pixels();
                    let hit = hitboxes(&app);
                    app.extra.motion.full_canvas = false;
                    app.paint();
                    let (split, kept, transient) = app.extra.motion.test_footprint().unwrap();
                    assert!(split && kept < stored && transient == 0);
                    let second = app.extra.motion.test_pixels();
                    assert_eq!(first.len(), second.len());
                    let exact = hit == hitboxes(&app);
                    let mut different = 0;
                    let mut peak = 0;
                    let mut where_at = (0, 0);
                    for (i, (&a, &b)) in first.iter().zip(&second).enumerate() {
                        if a == b {
                            continue;
                        }
                        different += 1;
                        for shift in [0, 8, 16] {
                            let delta = ((a >> shift) & 255).abs_diff((b >> shift) & 255);
                            if delta > peak {
                                peak = delta;
                                where_at = (i % w, i / w);
                            }
                        }
                    }
                    if different != 0 || !exact {
                        println!("diff case={comparisons} changed={different} max_channel={peak} at={where_at:?} hitboxes_equal={exact}");
                    }
                    maximum = maximum.max(peak);
                    ok &= exact && peak <= 1;
                    comparisons += 1;
                    // Serve pending controller/fixture messages between
                    // comparisons. Never spend several seconds drawing an
                    // artificial sequence in a single UI event.
                    app = pump(app, 12, false);
                    if !dark && over.is_none() {
                        println!("compact={compact} stored_full_bytes={stored} scratch_full_bytes={canvas} stored_split_bytes={kept} scratch_split_bytes={transient} saved_retained_bytes={} saved_bitmap_bytes={}",stored-kept,stored+canvas-kept);
                    }
                }
                // Preserve the geometry and pixels even if a badge arrives
                // in the same event burst as entry/exit of a hovered row.
                app.hover = None;
                app.paint();
                for (over, n) in [
                    (Some(Action::Select(0)), 5),
                    (Some(Action::Select(1)), 7),
                    (Some(Action::Select(2)), 0),
                    (None, 0),
                ] {
                    app.hover = over;
                    app.items[1].unread = n;
                    app.paint_badges();
                    let incremental = app.extra.motion.test_pixels();
                    let hits = hitboxes(&app);
                    app.extra.motion.full_canvas = true;
                    app.paint();
                    let reference = app.extra.motion.test_pixels();
                    let delta = incremental
                        .iter()
                        .zip(&reference)
                        .filter(|(a, b)| a != b)
                        .count();
                    let same = hits == hitboxes(&app);
                    if delta != 0 || !same {
                        let first = incremental
                            .iter()
                            .zip(&reference)
                            .position(|(a, b)| a != b)
                            .map(|i| (i % w, i / w));
                        println!("hover_mismatch compact={compact} dark={dark} n={n} delta={delta} hit={same} first={first:?}");
                    }
                    ok &= delta == 0 && same;
                    app.extra.motion.full_canvas = false;
                    app.paint();
                }
                app = pump(app, 20, false);
            }
        }
        app.cfg["compact"] = json!(false);
        app.cfg["theme"] = json!(1);
        app.hover = None;
        app.layout(false);
        app = pump(app, 230, false);
        let gdi = GetGuiResources(GetCurrentProcess(), 0);
        let (mut old, mut new) = (Vec::new(), Vec::new());
        for round in 0..6 {
            for full in [round % 2 == 0, round % 2 != 0] {
                app.extra.motion.full_canvas = full;
                app.paint();
                GdiFlush();
                for i in 0..10 {
                    app.hover = Some(Action::Select(i % 3));
                    let t = Instant::now();
                    app.paint();
                    GdiFlush();
                    let elapsed = t.elapsed().as_micros();
                    if full {
                        old.push(elapsed);
                    } else {
                        new.push(elapsed);
                    }
                    if i % 3 == 2 {
                        app = pump(app, 12, false);
                    }
                }
            }
        }
        stat(&mut old, "full");
        stat(&mut new, "split");
        app.extra.motion.full_canvas = false;
        app.hover = None;
        app.paint();
        let mut partial = Vec::new();
        for i in 0..60 {
            app.hover = Some(Action::Select(i % 3));
            let t = Instant::now();
            app.paint_badges();
            GdiFlush();
            partial.push(t.elapsed().as_micros());
            if i % 10 == 9 {
                app = pump(app, 12, false);
            }
        }
        stat(&mut partial, "hover_rows");
        app.hover = None;
        app.extra.motion.full_canvas = false;
        app.paint();
        let after = GetGuiResources(GetCurrentProcess(), 0);
        let before_badge = app.extra.motion.test_pixels();
        app.items[1].unread = 7;
        app.paint_badges();
        let with_badge = app.extra.motion.test_pixels();
        app.items[1].unread = 0;
        app.paint_badges();
        let cleared = app.extra.motion.test_pixels();
        let badge = before_badge != with_badge && before_badge == cleared;
        let diagnostic = |app: &App| {
            (
                IsIconic(app.h),
                app.extra.motion.test_footprint(),
                app.extra.badge_backgrounds.len(),
            )
        };
        println!(
            "before_minimize={:?} hung={}",
            diagnostic(&app),
            IsHungAppWindow(app.h)
        );
        app.action(Action::Min);
        println!("initial_minimize={:?}", diagnostic(&app));
        let h = app.h;
        let mut previous = None;
        let mut state = true;
        assert_ne!(SetTimer(h, STOP, 230, None), 0);
        app = dispatch_messages(app, |m| {
            let now = IsIconic(h) != 0;
            let detail = if m.message == EVENT || m.message == WM_TIMER {
                m.wParam
            } else {
                0
            };
            if state != now {
                println!(
                    "iconic_changed={state}->{now} prior={previous:?} next=({}, {}, {detail})",
                    m.hwnd == h,
                    m.message
                );
            }
            previous = Some((m.hwnd == h, m.message, detail));
            state = now;
            !(m.hwnd == h && m.message == WM_TIMER && m.wParam == STOP)
        });
        KillTimer(h, STOP);
        println!("after_minimize={:?}", diagnostic(&app));
        let released = IsIconic(app.h) != 0
            && app.extra.motion.test_footprint().is_none()
            && app.extra.badge_backgrounds.is_empty();
        ShowWindow(app.h, SW_SHOWNOACTIVATE);
        app = pump(app, 350, false);
        let restored = IsIconic(app.h) == 0
            && app.extra.motion.test_footprint().is_some_and(|v| v.0)
            && exact(&app, app.selected);
        println!("compared={comparisons} max_channel_diff={maximum} equivalent={ok} badge_roundtrip={badge} released_minimized={released} restored={restored} gdi_start={gdi} gdi_end={after}");
        finish(app);
        assert!(ok && badge && released && restored && after <= gdi + 4);
    }
}
