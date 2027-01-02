//! Cross-monitor tests move only a Strata test host. The pointer, keyboard,
//! chat editors, real settings and the machine's scale settings are untouched.
use super::*;

#[derive(Clone, Copy)]
struct Screen {
    monitor: HMONITOR,
    work: RECT,
    dpi: i32,
    primary: bool,
}
unsafe extern "system" fn screen(m: HMONITOR, _dc: HDC, _r: *mut RECT, arg: LPARAM) -> BOOL {
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    let (mut x, mut y) = (0, 0);
    if GetMonitorInfoW(m, &mut info) != 0
        && GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y) == 0
    {
        (*(arg as *mut Vec<Screen>)).push(Screen {
            monitor: m,
            work: info.rcWork,
            dpi: x as i32,
            primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    1
}
unsafe fn screens() -> Vec<Screen> {
    let mut v: Vec<Screen> = vec![];
    EnumDisplayMonitors(null_mut(), null(), Some(screen), &mut v as *mut _ as _);
    // Always return to the primary last, regardless of scale, enumeration
    // order, negative origins, or a portrait display on the left.
    v.sort_by_key(|m| (m.primary, m.dpi));
    for s in &v {
        println!(
            "monitor primary={} dpi={} work={}x{} origin={},{}",
            s.primary,
            s.dpi,
            s.work.right - s.work.left,
            s.work.bottom - s.work.top,
            s.work.left,
            s.work.top
        );
    }
    v
}

impl Screen {
    fn contains(self, [l, t, r, b]: [i32; 4]) -> bool {
        l >= self.work.left && t >= self.work.top && r <= self.work.right && b <= self.work.bottom
    }
    unsafe fn fit(self, app: &App, index: usize) -> bool {
        let Some(item) = app.items.get(index) else {
            return false;
        };
        app.selected == index
            && !item.parked()
            && item.c.valid()
            && MonitorFromWindow(app.h, MONITOR_DEFAULTTONULL) == self.monitor
            && GetDpiForWindow(app.h) as i32 == self.dpi
            && self.contains(rect_of(app.h))
            && app.side() == 216
            && exact(app, index)
    }
}

// The timed sections cover synchronous UI-thread work only. They exclude
// deliberate pacing, asynchronous DWM presentation and test observations.
fn timing(label: &str, samples: &mut [u128]) {
    samples.sort_unstable();
    let n = samples.len();
    println!(
        "sync={label} n={n} p95_us={} max_us={} over16ms={} over50ms={}",
        samples[(n * 95).div_ceil(100) - 1],
        samples[n - 1],
        samples.iter().filter(|&&us| us > 16_667).count(),
        samples.iter().filter(|&&us| us > 50_000).count()
    );
}

// Compare the inside of Strata's own avatar with its 40x40 model. Keep
// away from the circular edge, unread dot and overlaid platform mark. A
// GDI+ bicubic stretch at 200% may blend adjacent pixels.
unsafe fn portrait_matches(app: &App, row: usize, image: &[u32]) -> bool {
    if image.len() != 1600 {
        return false;
    }
    let dc = GetDC(app.h);
    if dc.is_null() {
        return false;
    }
    let d = app.dpi();
    let mut good = 0;
    for y in [9, 12, 15, 18, 21, 24] {
        for x in [9, 12, 15, 18, 21] {
            let actual = GetPixel(dc, (28 + x) * d / 96, (86 + row as i32 * 68 + y) * d / 96);
            let expected = image[(y * 40 + x) as usize];
            let rgb = actual.swap_bytes() >> 8;
            if actual != u32::MAX
                && [0u32, 8, 16].into_iter().all(|shift| {
                    ((rgb >> shift) & 255u32).abs_diff((expected >> shift) & 255) <= 45
                })
            {
                good += 1;
            }
        }
    }
    ReleaseDC(app.h, dc);
    good >= 21
}

unsafe fn indicators(app: &App, i: usize) -> bool {
    let Some(item) = app.items.get(i) else {
        return false;
    };
    let Some(row) = i.checked_sub(app.scroll) else {
        return false;
    };
    if item.parked() || !item.c.valid() || app.selected != i {
        return false;
    }
    let avatar = portrait_matches(app, row, &item.avatar);
    let drawn = row_lit(app.h, row, false, app.dpi());
    let observation = badge::read(
        item.c.h,
        item.c.kind,
        None,
        true,
        item.watch.observed_navigation(),
        true,
    );
    let available = observation.as_ref().is_some_and(|o| o.avatar.len() == 1600);
    let source = observation.and_then(|o| o.count.map(|n| (n, o.unknown)));
    let model = (item.unread, item.watch.unknown);
    let reliable = item.watch.reliable() && !item.watch.provisional();
    if !reliable {
        let probe = badge::read(
            item.c.h,
            item.c.kind,
            None,
            false,
            item.watch.observed_navigation(),
            true,
        )
        .and_then(|o| o.count);
        let history = &item.watch.samples;
        println!(
            "no_avatar={probe:?} nav={:?} paused={} provisional={} recent={:?}",
            item.watch.observed_navigation().message,
            item.watch.paused,
            item.watch.provisional(),
            &history[history.len().saturating_sub(6)..]
        );
    }
    println!("row={} portrait_drawn={avatar} avatar_region={available} source_count_dot={source:?} model_count_dot={model:?} reliable={reliable} rail_positive={drawn:?}",row+1);
    // A prior valid portrait may be retained even if the client cannot
    // supply a new frame. Never treat an unreadable badge as a zero.
    avatar && reliable && source == Some(model) && drawn == Some(model.0 > 0)
}

unsafe fn verify_rail(mut app: Box<App>, index: usize, stage: &str) -> (Box<App>, bool) {
    // An observation can change between painting and the independent
    // probe. Retry through normal dispatch without forcing a redraw.
    for retry in 0..=3 {
        if retry != 0 {
            app = pump(app, 280, false);
        }
        if indicators(&app, index) {
            println!("rail_at={stage} retries={retry} ok=true");
            return (app, true);
        }
    }
    println!("rail_at={stage} ok=false");
    (app, false)
}

unsafe fn visit(
    mut app: Box<App>,
    s: Screen,
    index: usize,
    live: bool,
    lost_size: bool,
) -> (Box<App>, bool) {
    let h = app.h;
    if app.selected != index || index >= app.items.len() {
        return (app, false);
    }
    let client = app.items[index].c.h;
    let kind = app.items[index].c.kind;
    let seq = 1 + app.items[..index]
        .iter()
        .filter(|v| v.c.kind == kind)
        .count();
    let from = GetDpiForWindow(h);
    println!(
        "account={}#{seq} from_dpi={from} to_dpi={} lost_size={lost_size}",
        APPS[kind].0, s.dpi
    );
    let mut r: RECT = zeroed();
    if GetWindowRect(h, &mut r) == 0 {
        return (app, false);
    }
    let target = placement::Bounds::from_cfg(&json!({}), s.work, s.dpi);
    let start = POINT {
        x: r.left + 50,
        y: r.top + 15,
    };
    let mut move_to = caption::Travel::new(r, start, 3);
    let mut applied = true;
    let mut moves = Vec::with_capacity(12);
    let mut translations = Vec::with_capacity(12);
    app = desktop::during(app, || {
        SendMessageW(h, WM_ENTERSIZEMOVE, 0, 0);
        for p in 1..=12 {
            let prior_dpi = GetDpiForWindow(h);
            let t = Instant::now();
            applied &= move_to.apply(
                h,
                POINT {
                    x: start.x + (target.x - r.left) * p / 12,
                    y: start.y + (target.y - r.top) * p / 12,
                },
            );
            let us = t.elapsed().as_micros();
            moves.push(us);
            if prior_dpi == GetDpiForWindow(h) {
                translations.push(us);
            } else {
                println!("dpi_change_us={us}");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // A nested native size loop may consume WM_SIZE before the outer
        // move ends. Simulate the missing flag on owned fixtures only.
        if lost_size && !live {
            applied &= desktop::resize(h, |a| a.extra.motion.changed = false);
        }
        SendMessageW(h, WM_EXITSIZEMOVE, 0, 0);
    });
    app = pump(app, 375, false);
    timing("move", &mut moves);
    if !translations.is_empty() {
        timing("translation", &mut translations);
    }
    let moved = s.fit(&app, index);
    let Some(item) = app.items.get(index).filter(|v| v.c.h == client) else {
        return (app, false);
    };
    println!("move_fit={moved} host={:?} frame={:?} child={:?} dpi_host={} dpi_layout={} dpi_frame={} dpi_child={}",
        rect_of(h),rect_of(item.frame),rect_of(client),GetDpiForWindow(h),app.dpi(),
        GetDpiForWindow(item.frame),GetDpiForWindow(client));
    // A resize can conceal stale pixels left by the display transition.
    let mut rail = true;
    let mut edges_ok = true;
    if live {
        (app, rail) = verify_rail(app, index, "move");
        edges_ok &= edges::check(&app, index, "move");
    }
    let mut base: RECT = zeroed();
    GetWindowRect(h, &mut base);
    // WM_DPICHANGED preserves logical dimensions. Alternate sizes if the
    // previous visit already ended at the smaller target.
    let shrink = base.right - base.left > target.width - 25 * s.dpi / 96;
    let goal_w = target.width - if shrink { 50 * s.dpi / 96 } else { 0 };
    let goal_h = target.height - if shrink { 30 * s.dpi / 96 } else { 0 };
    let initial = POINT {
        x: base.right,
        y: base.bottom,
    };
    let mut border = caption::Border::new(
        HTBOTTOMRIGHT,
        base,
        initial,
        POINT {
            x: 880 * s.dpi / 96,
            y: 640 * s.dpi / 96,
        },
    );
    let mut sizes = Vec::with_capacity(10);
    let mut with_paint = Vec::with_capacity(10);
    app = desktop::during(app, || {
        SendMessageW(h, WM_ENTERSIZEMOVE, 0, 0);
        for p in 1..=10 {
            let t = Instant::now();
            let dx = goal_w - (base.right - base.left);
            let dy = goal_h - (base.bottom - base.top);
            applied &= border.apply(
                h,
                POINT {
                    x: initial.x + dx * p / 10,
                    y: initial.y + dy * p / 10,
                },
            );
            // Service this host's native timers during the nested size loop.
            let mut msg = zeroed();
            for _ in 0..4 {
                if PeekMessageW(&mut msg, h, WM_TIMER, WM_TIMER, PM_REMOVE) == 0 {
                    break;
                }
                DispatchMessageW(&msg);
            }
            sizes.push(t.elapsed().as_micros());
            // Include the host's deferred paint in a second budget so
            // shifting work out of WM_SIZE cannot hide rendering cost.
            if PeekMessageW(&mut msg, h, WM_PAINT, WM_PAINT, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
            with_paint.push(t.elapsed().as_micros());
            std::thread::sleep(Duration::from_millis(16));
        }
        SendMessageW(h, WM_EXITSIZEMOVE, 0, 0);
    });
    app = pump(app, 400, false);
    timing("resize", &mut sizes);
    timing("resize_and_paint", &mut with_paint);
    let aligned = s.fit(&app, index);
    let chrome = aligned && caption_grid(&app, false);
    if live {
        edges_ok &= edges::check(&app, index, "resize");
    }
    let actual = rect_of(h);
    let resized = actual != [base.left, base.top, base.right, base.bottom]
        && actual[2] - actual[0] == goal_w
        && actual[3] - actual[1] == goal_h;
    ShowWindow(h, SW_MAXIMIZE);
    app = pump(app, 425, false);
    let maximized = IsZoomed(h) != 0 && s.fit(&app, index) && caption_grid(&app, false);
    if live {
        edges_ok &= edges::check(&app, index, "maximize");
    }
    let max_rect = rect_of(h);
    ShowWindow(h, SW_RESTORE);
    app = pump(app, 425, false);
    let restored =
        IsZoomed(h) == 0 && s.fit(&app, index) && rect_of(h) == actual && caption_grid(&app, false);
    if live {
        let after_restore;
        (app, after_restore) = verify_rail(app, index, "restore");
        rail &= after_restore;
        edges_ok &= edges::check(&app, index, "restore");
    }
    let same = app.items.get(index).is_some_and(|v| v.c.h == client);
    let ok = applied
        && same
        && aligned
        && chrome
        && moved
        && resized
        && maximized
        && restored
        && rail
        && edges_ok;
    println!("account={}#{seq} dpi={} move_fit={moved} resized={resized} resize_fit={aligned} header={chrome} zoom={max_rect:?} max_fit={maximized} restored={restored} rail_checked={live} ok={ok}",APPS[kind].0,s.dpi);
    (app, ok)
}

unsafe fn exercise(mut app: Box<App>, displays: &[Screen], live: bool) -> (Box<App>, bool) {
    let Some(primary) = displays.last().filter(|m| m.primary) else {
        println!("primary screen not found");
        return (app, false);
    };
    let clients: Vec<_> = app.items.iter().map(|v| v.c.h).collect();
    app.cfg["compact"] = json!(false);
    app.layout(false);
    let mut ok = !clients.is_empty();
    let home = placement::Bounds::from_cfg(
        &json!({"bounds":{
            "x":primary.work.left+20, "y":primary.work.top+20,
            "width":1280*primary.dpi/96, "height":830*primary.dpi/96, "max":false
        }}),
        primary.work,
        primary.dpi,
    );
    for (i, child) in clients.iter().enumerate() {
        // Cover the ambiguous drop where the wider window still occupies
        // more pixels on the original display than the portrait monitor.
        let home = if !live && i == 0 {
            placement::Bounds {
                x: primary.work.left,
                y: primary.work.top,
                width: primary.work.right - primary.work.left,
                height: primary.work.bottom - primary.work.top,
                max: false,
            }
        } else {
            home
        };
        if app.items.get(i).is_none_or(|v| v.c.h != *child) {
            return (app, false);
        }
        app.action(Action::Select(i));
        // Recreate the reported oversized starting geometry for each
        // client before dragging from the main display to the portrait one.
        ok &= SetWindowPos(
            app.h,
            null_mut(),
            home.x,
            home.y,
            home.width,
            home.height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        ) != 0;
        app = pump(app, 285, false);
        let ready = primary.fit(&app, i);
        println!(
            "primary_start slot={} rect={:?} fit={ready}",
            i + 1,
            rect_of(app.h)
        );
        ok &= ready;
        for lost_size in [false, true] {
            if lost_size && live {
                break;
            }
            for &display in displays {
                let pass;
                (app, pass) = visit(app, display, i, live, lost_size);
                ok &= pass;
            }
        }
        if live
            && app
                .items
                .get(i)
                .is_some_and(|v| v.c.valid() && v.c.h == *child)
        {
            // The harness has its own settings file. Keep the system and
            // all third-party preferences untouched while testing both tints.
            let mut passed = true;
            for theme in [2, 0] {
                app.cfg["theme"] = json!(theme);
                app.action(Action::Collapse);
                app = pump(app, 520, false);
                let compact = theme == 2;
                let pass = app.extra.slide.is_none()
                    && app.side() == sidebar::endpoint(compact)
                    && exact(&app, i)
                    && edges::check(
                        &app,
                        i,
                        if compact {
                            "compact_dark"
                        } else {
                            "expanded_system"
                        },
                    );
                println!(
                    "slot={} compact={compact} theme={theme} aligned={pass}",
                    i + 1
                );
                passed &= pass;
            }
            app.action(Action::Min);
            app = pump(app, 360, false);
            let mini = IsIconic(app.h) != 0;
            ShowWindow(app.h, SW_RESTORE);
            app = pump(app, 550, false);
            let restored = IsIconic(app.h) == 0
                && primary.fit(&app, i)
                && edges::check(&app, i, "unminimized");
            let rail;
            (app, rail) = verify_rail(app, i, "unminimized");
            println!(
                "slot={} minimize={mini} unminimized={restored} rail={rail}",
                i + 1
            );
            ok &= passed && mini && restored && rail;
        }
    }
    ok &=
        app.items.len() == clients.len() && app.items.iter().zip(clients).all(|(v, h)| v.c.h == h);
    (app, ok)
}

#[test]
#[ignore = "move managed fixtures across physical displays with native DPI changes"]
fn switch_screens() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let displays = screens();
        assert!(
            displays.len() >= 2,
            "cross-screen check requires two displays"
        );
        let (app, _children) = install();
        let (app, ok) = exercise(app, &displays, false);
        finish(app);
        assert!(ok);
    }
}

unsafe fn actual(idle: bool) {
    init();
    let _com = notify::Apartment::enter();
    let displays = screens();
    let before = standalone_clients();
    if !idle {
        if displays.len() == 1 && std::env::var("STRATA_ALLOW_PRIMARY_ONLY").as_deref() == Ok("1") {
            println!("primary_only=true cross_screen=unverified");
        } else {
            assert!(
                displays.len() >= 2,
                "cross-screen check requires two displays"
            );
        }
        if let Ok(expected) = std::env::var("STRATA_EXPECT_WEIXIN") {
            assert_eq!(
                before.iter().filter(|(c, _)| c.kind == 0).count(),
                expected
                    .parse::<usize>()
                    .expect("expected Weixin window count")
            );
        }
    }
    let mut app = test_host();
    app.cfg["badge"] = json!(!idle);
    app.cfg["combine_tray"] = json!(false);
    let path = std::env::temp_dir().join(format!(
        "strata-display-test-{}.json",
        GetCurrentProcessId()
    ));
    app.path = path.clone();
    for (c, _) in &before {
        app.choose(c.clone());
        app.layout(false);
        app = pump(app, 400, false);
    }
    let mut ok = app.items.len() == before.len();
    println!(
        "measurement_pid={} clients={} detection={}",
        GetCurrentProcessId(),
        app.items.len(),
        !idle
    );
    SetTimer(app.h, 1, 1800, None);
    SetTimer(app.h, 2, 100, None);
    if idle {
        let seconds = std::env::var("STRATA_CHECK_SECONDS")
            .ok()
            .and_then(|x| x.parse::<u64>().ok())
            .unwrap_or(90)
            .clamp(10, 600);
        let start = Instant::now();
        while start.elapsed().as_secs() < seconds && ok {
            app = pump(app, 1000, false);
            ok &= app.items.len() == before.len()
                && app.items.iter().all(|v| {
                    v.c.valid() && v.unread == 0 && !v.watch.paused && GetParent(v.c.h) == v.frame
                });
            if IsWindow(app.h) == 0 {
                break;
            }
        }
        println!(
            "disabled_s={} clients={} stable={ok}",
            start.elapsed().as_secs(),
            app.items.len()
        );
    } else if ok {
        let pass;
        (app, pass) = exercise(app, &displays, true);
        ok &= pass;
    }
    while !app.restore_all() {
        settle(&mut app, 350);
    }
    settle(&mut app, 650);
    finish(app);
    for (i, (c, state)) in before.iter().enumerate() {
        let same = State::get(c).is_some_and(|s| state.compare(&s, c.kind));
        let seq = 1 + before[..i].iter().filter(|(v, _)| v.kind == c.kind).count();
        println!("account={}#{seq} restored={same}", APPS[c.kind].0);
        ok &= same;
    }
    let _ = fs::remove_file(path);
    assert!(ok);
}

#[test]
#[ignore = "explicit real client DPI round trip"]
fn real_screens() {
    unsafe { actual(false) }
}

#[test]
#[ignore = "explicit real client idle measurement with detection off"]
fn real_no_badges() {
    unsafe { actual(true) }
}
