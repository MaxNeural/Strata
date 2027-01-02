//! On native windows with the production message loop. The only client
//! that receives a synthetic badge or size counter is a fixture we own.
use super::*;

unsafe fn work_live(app: &App, idx: usize) -> bool {
    let v = &app.items[idx];
    let park = GetParent(v.frame);
    let r = rect_of(park);
    let p = POINT {
        x: (r[0] + r[2]) / 2,
        y: (r[1] + r[3]) / 2,
    };
    let hit = WindowFromPoint(p);
    v.c.kind == 4
        && v.safely_parked()
        && invisible_park(park)
        && !MonitorFromWindow(park, MONITOR_DEFAULTTONULL).is_null()
        && !MonitorFromWindow(v.c.h, MONITOR_DEFAULTTONULL).is_null()
        && GetAncestor(hit, GA_ROOT) != park
        && GetForegroundWindow() != park
}

#[test]
#[ignore = "compare offscreen and transparent placement, no real client"]
fn work_visibility() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let (mut app, owners) = install();
        assert_eq!(app.selected, 0);
        assert!(work_live(&app, 1));
        let v = &app.items[1];
        let park = GetParent(v.frame);
        let child = v.c.h;
        let r = rect_of(park);
        let before = GetForegroundWindow();
        let count = || GetPropW(child, windows_sys::core::w!("Strata.Fixture.PrintCount")) as usize;
        let prints = count();
        let place = |x, y| {
            SetWindowPos(
                park,
                null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
            )
        };
        let c = rect_of(child);
        assert_ne!(
            place(GetSystemMetrics(SM_XVIRTUALSCREEN) - (c[2] - c[0]) - 256, 0),
            0
        );
        app = pump(app, 160, false);
        assert!(MonitorFromWindow(child, MONITOR_DEFAULTTONULL).is_null());
        change(&app, &owners, 1, 106, 256 | 32);
        app = pump(app, 2300, false);
        assert!(!lit(&app, 1) && app.items[1].unread == 0);
        assert_ne!(place(r[0], r[1]), 0);
        let restored;
        (app, restored) = wait_for(app, 1, (6, false), 3000);
        println!("offscreen_stale_ms=2300 restored_us={restored} park={}x{} transparent={} selected={} focus_unchanged={}",r[2]-r[0],r[3]-r[1],work_live(&app,1),app.selected,before==GetForegroundWindow());
        for (value, flags) in [(0, 0), (1, 32), (2, 16), (0, 0), (6, 32), (0, 16)] {
            change(
                &app,
                &owners,
                1,
                if value == 0 { 2 } else { 100 + value },
                flags | 256,
            );
            let t;
            (app, t) = wait_for(app, 1, (value as u32, false), 3300);
            println!(
                "wecom_parked=true count={value} delay_us={t} sidebar={} event={}",
                lit(&app, 1),
                flags == 16
            );
            assert!(work_live(&app, 1) && app.selected == 0 && exact(&app, 0));
        }
        assert_eq!(count(), prints);
        finish(app);
    }
}

unsafe fn press(app: &App) -> bool {
    let Some(events) = diagnostic::click(app, Action::Collapse) else {
        return false;
    };
    events
        .into_iter()
        .all(|(m, w, l)| PostMessageW(app.h, m, w, l) != 0)
}

unsafe fn travel(mut app: Box<App>, fixture: bool) -> (Box<App>, bool) {
    let h = app.h;
    let i = app.selected;
    let (kind, frame, child) = app
        .items
        .get(i)
        .map_or((99, null_mut(), null_mut()), |v| (v.c.kind, v.frame, v.c.h));
    let sizes = || {
        if fixture && !child.is_null() {
            GetPropW(child, windows_sys::core::w!("Strata.Fixture.Sizes")) as usize
        } else {
            0
        }
    };
    let initial = sizes();
    let d = app.dpi();
    let start = app.side();
    let to = sidebar::endpoint(!app.on("compact"));
    let mut origin = POINT { x: 0, y: 0 };
    ClientToScreen(h, &mut origin);
    let samples = std::cell::RefCell::new(vec![(0u128, start)]);
    let aligned = std::cell::Cell::new(true);
    // Only on the three synthetic HWNDs. Sample their fixed, solid
    // marker just before the next tick to detect stale client pixels.
    let probe = fixture && !child.is_null() && std::env::var_os("STRATA_TRACK_PAINT").is_some();
    let markers = std::cell::Cell::new((0usize, 0usize));
    if SetTimer(h, STOP, 700, None) == 0 || !press(&app) {
        KillTimer(h, STOP);
        return (app, false);
    }
    let run = Instant::now();
    app = dispatch_messages(app, |m| {
        let width = GetPropW(h, windows_sys::core::w!("Strata.RailDips")) as usize as i32;
        if probe
            && width != start
            && m.hwnd == h
            && m.message == WM_TIMER
            && m.wParam == sidebar::TIMER
        {
            let dc = GetDC(child);
            let scale = GetDpiForWindow(child) as i32;
            if !dc.is_null() {
                let at = |x| GetPixel(dc, x * scale / 96, 41 * scale / 96);
                let mark = at(15) == 0x1540c6
                    && at(46) == 0x1540c6
                    && at(9) != 0x1540c6
                    && at(54) != 0x1540c6;
                let (good, total) = markers.get();
                markers.set((good + usize::from(mark), total + 1));
                ReleaseDC(child, dc);
            }
        }
        let mut trace = samples.borrow_mut();
        let last = trace.last().unwrap().1;
        if width != last {
            trace.push((run.elapsed().as_micros(), width));
            if (width - last) * (to - start) < 0
                || !(sidebar::NARROW..=sidebar::WIDE).contains(&width)
                || (!frame.is_null() && rect_of(frame)[0] != origin.x + width * d / 96)
            {
                aligned.set(false);
            }
        }
        width != to && !(m.hwnd == h && m.message == WM_TIMER && m.wParam == STOP)
    });
    KillTimer(h, STOP);
    app = pump(app, 95, false);
    let trace = samples.into_inner();
    let changes = sizes().saturating_sub(initial);
    let mut gaps: Vec<_> = trace.windows(2).map(|p| p[1].0 - p[0].0).collect();
    let n = gaps.len();
    if !fixture && n >= 3 {
        // The first interval includes the click and cold artwork generation.
        // Distinguish it from animation stalls and the final client layout.
        let middle = &gaps[1..n - 1];
        println!(
            "rail_time kind={kind} first_us={} motion_max_us={} motion_over50={} last_us={}",
            gaps[0],
            middle.iter().max().unwrap(),
            middle.iter().filter(|&&t| t > 50_000).count(),
            gaps[n - 1]
        );
    }
    gaps.sort_unstable();
    let duration = trace.last().unwrap().0;
    let stable = app.side() == to
        && app.extra.slide.is_none()
        && app.selected == i
        && (0..app.items.len()).all(|j| exact(&app, j));
    let ok =
        stable && aligned.get() && n >= 4 && changes <= 1 && duration > 0 && duration < 600_000;
    println!("kind={kind} dpi={d} from={start} to={to} frames={n} duration_us={duration} median_us={} max_us={} aligned={} stable={stable} fixture_sizes={:?}",gaps.get(n/2).copied().unwrap_or(0),gaps.last().copied().unwrap_or(0),aligned.get(),fixture.then_some(changes));
    let markers_ok = if probe {
        let (good, total) = markers.get();
        println!("marker_ok={good} marker_frames={total} kind={kind}");
        total > 0 && good * 10 >= total * 9
    } else {
        true
    };
    if !ok {
        println!("trace={trace:?}");
    }
    (app, ok && markers_ok)
}

unsafe fn temp_settings(app: &mut App) -> PathBuf {
    let path = std::env::temp_dir().join(format!("Strata-slide-{}.json", GetCurrentProcessId()));
    app.path = path.clone();
    path
}

#[test]
#[ignore = "use three owned windows and a disposable settings file"]
fn rail_cache() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let (mut app, _owners) = install();
        let path = temp_settings(&mut app);
        fs::write(&path, b"{}").unwrap();
        let read = || serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap();
        let toggle = |app: &mut App, reused: bool| {
            app.action(Action::Collapse);
            let slide = app.extra.slide.as_ref().expect("animations disabled");
            assert_eq!(slide.reused, reused);
            app.layout(false);
            assert!(app.extra.pending_rail.is_some());
        };
        toggle(&mut app, false);
        // Badges are painted live and must not invalidate static glyphs.
        app.items[1].unread = 2;
        toggle(&mut app, true);
        app.items[1].unread = 0;
        let key = app.extra.keys[1].clone();
        app.cfg["notes"][&key]["name"] = json!("测试");
        toggle(&mut app, false);
        app.cfg["notes"][&key]["mode"] = json!(0);
        toggle(&mut app, false);
        app.items[1].avatar = vec![0xff557722; 32 * 32];
        toggle(&mut app, false);
        app.cfg["theme"] = json!(if app.dark() { 1 } else { 2 });
        toggle(&mut app, false);
        app.selected = 2;
        app.layout(false);
        toggle(&mut app, false);
        assert_eq!(read(), json!({}));
        app = pump(app, 1300, false);
        assert!(app.extra.pending_rail.is_none());
        assert_eq!(read()["compact"], json!(false));
        toggle(&mut app, false);
        finish(app);
        assert_eq!(read()["compact"], json!(true));
        fs::remove_file(&path).unwrap();
        println!("reused=true live_badge=true invalidated_by_name_avatar_theme_selection=true coalesced=true expired=true immediate_exit_saved=true");
    }
}

#[test]
#[ignore = "real sidebar clicks and timing on three owned client windows"]
fn slide() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let (mut app, owners) = install();
        let path = temp_settings(&mut app);
        let mut ok = true;
        let mut resources = vec![];
        for i in 0..3 {
            app.action(Action::Select(i));
            app = pump(app, 250, false);
            let other = (i + 1) % 3;
            change(&app, &owners, other, 101, 16);
            (app, _) = wait_for(app, other, (1, false), 1200);
            for _ in 0..20 {
                let valid;
                (app, valid) = travel(app, true);
                ok &= valid && lit(&app, other);
                resources.push(GetGuiResources(GetCurrentProcess(), 0));
            }
            change(&app, &owners, other, 2, 16);
            (app, _) = wait_for(app, other, (0, false), 1200);
        }
        let initial = app.side();
        assert!(press(&app));
        app = pump(app, 80, false);
        let mid = app.side();
        assert!((sidebar::NARROW + 1..sidebar::WIDE).contains(&mid));
        let [down, up] = diagnostic::click(&app, Action::Collapse).unwrap();
        PostMessageW(app.h, down.0, down.1, down.2);
        app = pump(app, 62, false);
        PostMessageW(app.h, up.0, up.1, up.2);
        app = pump(app, 310, false);
        let reversed = app.side() == initial
            && app.extra.slide.is_none()
            && exact(&app, app.selected)
            && app.extra.pressed_toggle.is_none()
            && GetCapture() != app.h;
        app.action(Action::Collapse);
        app.action(Action::Collapse);
        app = pump(app, 125, false);
        let immediate = app.side() == initial && app.extra.slide.is_none();
        app.action(Action::Collapse);
        app = pump(app, 55, false);
        app.action(Action::Select(0));
        app = pump(app, 260, false);
        let selected = app.selected == 0 && app.extra.slide.is_none() && exact(&app, 0);
        println!("reversal_at={mid} reversed={reversed} immediate={immediate} selection_interrupt={selected} gdi={resources:?}");
        ok &=
            reversed && immediate && selected && resources[resources.len() - 1] <= resources[3] + 8;
        println!("rail_round_trips={} stable={ok}", resources.len() / 2);
        assert!(app.restore_all() && app.items.is_empty());
        drop(owners);
        app.layout(false);
        app = pump(app, 200, false);
        for _ in 0..2 {
            let valid;
            (app, valid) = travel(app, false);
            ok &= valid;
        }
        finish(app);
        let _ = fs::remove_file(path);
        assert!(
            ok,
            "check slide timing, alignment, interruptions, GDI and idle mode"
        );
    }
}

// Compose only the manager's own rail from synthetic fixtures. No desktop
// or chat window is read by this preview.
#[test]
#[ignore = "review five intermediate frames rendered at the test host DPI"]
fn rail_preview() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let (mut app, owners) = install();
        let path = temp_settings(&mut app);
        change(&app, &owners, 1, 106, 0);
        (app, _) = wait_for(app, 1, (6, false), 1200);
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("previews");
        fs::create_dir_all(&dir).unwrap();
        for dark in [false, true] {
            app.cfg["theme"] = json!(if dark { 2 } else { 1 });
            app.cfg["compact"] = json!(true);
            app.layout(false);
            app.paint();
            app.action(Action::Collapse);
            let mut area: RECT = zeroed();
            GetClientRect(app.h, &mut area);
            let s = app
                .extra
                .slide
                .as_ref()
                .expect("system animations disabled");
            let w = s.band_width;
            let src = s.band.dc;
            let copy = CreateCompatibleDC(src);
            let image = CreateCompatibleBitmap(src, w * 5, area.bottom);
            let prev = SelectObject(copy, image);
            for (column, sw) in [88, 115, 153, 187, 216].into_iter().enumerate() {
                app.extra.slide.as_mut().unwrap().width = sw;
                app.paint_part(false);
                // All rail controls remain in the moving sidebar. Only two
                // interactive footer rows are allowed below Add Account.
                let d = app.dpi();
                let h = app.size().1;
                let footer: Vec<_> = app
                    .hits
                    .iter()
                    .filter(|(r, _)| r.left < sw * d / 96 && r.top >= (h - ui::FOOTER) * d / 96)
                    .map(|(_, a)| *a)
                    .collect();
                assert!(footer == [Action::Filter, Action::Settings]);
                assert!(app
                    .hits
                    .iter()
                    .any(|(r, a)| *a == Action::Collapse && r.right <= sw * d / 96));
                assert_ne!(
                    BitBlt(
                        copy,
                        column as i32 * w,
                        0,
                        w,
                        area.bottom,
                        src,
                        0,
                        0,
                        SRCCOPY
                    ),
                    0
                );
            }
            SelectObject(copy, prev);
            tests::output_panel(
                image,
                &dir.join(if dark {
                    "rail-dark.png"
                } else {
                    "rail-light.png"
                }),
            );
            DeleteObject(image);
            DeleteDC(copy);
            app.layout(false);
        }
        finish(app);
        let _ = fs::remove_file(path);
    }
}

#[test]
#[ignore = "opt-in real sidebar transition, exact frame and restoration check"]
fn real_slide() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let before = standalone_clients();
        let mut app = test_host();
        let path = temp_settings(&mut app);
        for (c, _) in &before {
            app.choose(c.clone());
            app.layout(false);
            app = pump(app, 420, false);
        }
        let mut ok = app.items.len() == before.len();
        SetTimer(app.h, 2, 100, None);
        for i in 0..app.items.len() {
            // Show the same viewport as a sidebar selection without
            // explicitly activating the installed client's editor.
            app.selected = i;
            app.layout(false);
            app = pump(app, 400, false);
            for _ in 0..2 {
                let valid;
                (app, valid) = travel(app, false);
                ok &= valid;
                for (j, v) in app.items.iter().enumerate() {
                    if v.c.kind == 4 && v.parked() {
                        let present = work_live(&app, j);
                        println!(
                            "wecom_transparent={present} reliable={} selected_kind={}",
                            v.watch.reliable(),
                            app.items[i].c.kind
                        );
                        ok &= present;
                    }
                }
            }
        }
        while !app.restore_all() {
            settle(&mut app, 250);
        }
        settle(&mut app, 650);
        finish(app);
        let _ = fs::remove_file(path);
        for (c, state) in &before {
            ok &= State::get(c).is_some_and(|s| state.compare(&s, c.kind));
        }
        assert!(ok, "check real transitions or restored client states");
    }
}
