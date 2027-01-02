use super::*;

pub(super) unsafe fn settled(mut app: Box<App>) -> Box<App> {
    let start = Instant::now();
    while !app.items[app.selected].work_measured() && start.elapsed() < Duration::from_secs(2) {
        app = pump(app, 50, false);
    }
    println!(
        "wecom_ready={} extra_wait_ms={}",
        app.items[app.selected].work_measured(),
        start.elapsed().as_millis()
    );
    app
}

// Start at real screen points on both sides of the old static drag strip,
// then sample *during capture*, before any post-release alignment can run.
pub(super) unsafe fn held_moves(mut app: Box<App>) -> (Box<App>, bool) {
    let h = app.h;
    let i = app.selected;
    let d = app.dpi();
    let frame = app.items[i].frame;
    let client = app.items[i].c.h;
    let outer = rect_of(h);
    let f = rect_of(frame);
    let mut good = true;
    let mut samples = 0;
    let mut worst = 0;
    for (x, y) in [(70, 12), (164, 19), (241, 11), (360, 19)] {
        let start = POINT {
            x: f[0] + x * d / 96,
            y: f[1] + y * d / 96,
        };
        let target = WindowFromPoint(start);
        if GetForegroundWindow() != h
            || GetAsyncKeyState(VK_LBUTTON as i32) < 0
            || !app.items[i].is_work_header(target)
        {
            println!(
                "blank=({x},{y}) foreground={} unexpected_target={}",
                GetForegroundWindow() == h,
                detect::class(target)
            );
            good = false;
            break;
        }
        let lp = ((start.y as u16 as isize) << 16) | start.x as u16 as isize;
        let mut down = MSG {
            hwnd: target,
            message: WM_NCLBUTTONDOWN,
            wParam: SendMessageW(target, WM_NCHITTEST, 0, lp) as usize,
            lParam: lp,
            pt: start,
            ..zeroed()
        };
        app.route_header(&mut down);
        let mut cap = caption::Caption::default();
        if down.hwnd != h || down.wParam != HTCAPTION as usize || !cap.begin(&mut app, &down) {
            println!("blank=({x},{y}) capture_failed");
            good = false;
            break;
        }
        app = desktop::during(app, || {
            let mut last = (0, 0);
            for end in [(128, 459), (91, 567), (-45, 12), (40, -20), (0, 0)] {
                for step in 1..=8 {
                    let dx = last.0 + (end.0 - last.0) * step / 8;
                    let dy = last.1 + (end.1 - last.1) * step / 8;
                    let next = POINT {
                        x: start.x + dx,
                        y: start.y + dy,
                    };
                    good &= cap.sample_move(h, next);
                    let r = rect_of(h);
                    let a = rect_of(frame);
                    let b = rect_of(client);
                    for j in 0..4 {
                        let delta = if j % 2 == 0 { dx } else { dy };
                        good &= r[j] == outer[j] + delta && a[j] == f[j] + delta;
                        worst = worst.max((a[j] - b[j]).abs());
                    }
                    samples += 1;
                }
                last = end;
            }
            cap.track(
                h,
                &MSG {
                    hwnd: h,
                    message: WM_LBUTTONUP,
                    pt: start,
                    ..zeroed()
                },
            );
        });
        app = pump(app, 60, false);
        good &= GetCapture() != h && !cap.active() && exact(&app, i) && rect_of(h) == outer;
    }
    good &= samples == 160 && worst == 0;
    println!(
        "wecom_held compact={} samples={samples} worst_offset_px={worst} success={good}",
        app.on("compact")
    );
    (app, good)
}

const POINTS: [(i32, i32, bool); 10] = [
    (26, 9, true),
    (184, 9, false),
    (240, 10, true),
    (240, 20, true),
    (164, 19, true),
    (240, 30, false),
    (365, 30, false),
    (25, 30, false),
    (478, 36, true),
    (478, 60, false),
];

pub(in crate::live) unsafe fn configure_fixture(client: HWND) {
    assert_ne!(
        SetPropW(
            client,
            windows_sys::core::w!("Strata.Fixture.WorkHeader"),
            1usize as _,
        ),
        0
    );
    SendMessageW(client, tests::CHANGE_BADGE, 2, 4);
}

// The off-screen timing fixture cannot use WindowFromPoint. Inspect the real
// window region outside the timed loop, also after the final child reflow.
pub(in crate::live) unsafe fn verify_offscreen(app: &mut App, stage: &str) {
    let start = Instant::now();
    while !app.items[app.selected].work_measured() && start.elapsed() < Duration::from_secs(2) {
        settle(app, 50);
    }
    let item = &app.items[app.selected];
    let header = GetWindow(item.frame, GW_CHILD);
    assert!(
        item.work_measured() && item.is_work_header(header),
        "{stage}"
    );
    assert_eq!(rect_of(item.c.h), rect_of(item.frame), "{stage}");
    assert_eq!(&rect_of(header)[..3], &rect_of(item.frame)[..3], "{stage}");
    let d = GetDpiForWindow(header) as i32;
    let region = CreateRectRgn(0, 0, 0, 0);
    assert!(!region.is_null());
    let loaded = GetWindowRgn(header, region) != RGN_ERROR;
    let valid = POINTS
        .into_iter()
        .all(|(x, y, draggable)| (PtInRegion(region, x * d / 96, y * d / 96) != 0) == draggable);
    DeleteObject(region);
    assert!(loaded && valid, "incorrect WeCom region {stage}");
    println!(
        "wecom_motion stage={stage} hit_points={} aligned=true",
        POINTS.len()
    );
}

#[test]
#[ignore = "synthetic WeCom header in a separate owned process"]
fn controls() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let mut app = make_host_with_style(false, WS_EX_APPWINDOW);
        let temp = std::env::temp_dir().join(format!(
            "Strata-fixture-header-{}.json",
            GetCurrentProcessId()
        ));
        assert!(!temp.exists());
        app.path = temp.clone();
        app.cfg["badge"] = json!(false);
        app.cfg["combine_tray"] = json!(false);
        app.cfg["compact"] = json!(false);
        let (owner, mut c) = tests::spawn(202);
        c.kind = 4;
        let client = c.h;
        assert_eq!(pid(client), owner.0.id());
        configure_fixture(client);
        app.choose(c);
        app.layout(true);
        SetTimer(app.h, 2, 100, None);
        app = pump(app, 520, false);
        app = settled(app);
        SetWindowTextW(app.h, w("Strata · 顶部拖动验证").as_ptr());
        SetForegroundWindow(app.h);
        let manual = std::env::var("STRATA_HEADER_MANUAL_MS").ok();
        let until = Instant::now()
            + Duration::from_secs(
                if manual.is_some() || std::env::var_os("STRATA_HEADER_ACTIVATE").is_some() {
                    18
                } else {
                    2
                },
            );
        while GetForegroundWindow() != app.h && Instant::now() < until {
            app = pump(app, 100, false);
        }
        let f = rect_of(app.items[0].frame);
        let d = GetDpiForWindow(app.h) as i32;
        let before = rect_of(app.h);
        let front = GetForegroundWindow() == app.h;
        println!("ready dpi={d} foreground={front} host={before:?} frame={f:?}");
        let mut ok = front && app.items[0].work_measured();
        for (x, y, drag) in POINTS {
            let p = POINT {
                x: f[0] + x * d / 96,
                y: f[1] + y * d / 96,
            };
            let over = WindowFromPoint(p);
            let correct = if drag {
                app.items[0].is_work_header(over) || over == app.h
            } else {
                over == client
            };
            println!(
                "point=({x},{y}) received={} expected_drag={drag} ok={correct}",
                detect::class(over)
            );
            ok &= correct;
        }
        if let Some(ms) = manual {
            let dur = ms.parse::<u32>().unwrap().min(180_000);
            let until = Instant::now() + Duration::from_millis(dur as _);
            let mut prev = (0, 0, 0, before);
            while Instant::now() < until {
                app = pump(app, 450, false);
                let now = (
                    GetPropW(client, windows_sys::core::w!("Strata.Fixture.Clicks")) as usize,
                    GetPropW(client, windows_sys::core::w!("Strata.Fixture.Seen")) as usize,
                    GetPropW(client, windows_sys::core::w!("Strata.Fixture.Drags")) as usize,
                    rect_of(app.h),
                );
                if prev != now {
                    println!(
                        "clicks={} seen={} native_drags={} host={:?}",
                        now.0, now.1, now.2, now.3
                    );
                    prev = now;
                }
                if now.1 == 31 && now.3 != before && GetCapture() != app.h {
                    app = pump(app, 650, false);
                    break;
                }
            }
            ok &= prev.1 == 31 && prev.3 != before;
        } else {
            let held;
            (app, held) = held_moves(app);
            ok &= held;
        }
        let clicks = GetPropW(client, windows_sys::core::w!("Strata.Fixture.Clicks")) as usize;
        let drags = GetPropW(client, windows_sys::core::w!("Strata.Fixture.Drags")) as usize;
        println!(
            "host_after={:?} child_fit={} clicks={clicks} drags={drags}",
            rect_of(app.h),
            exact(&app, 0)
        );
        let aligned = exact(&app, 0);
        KillTimer(app.h, 2);
        finish(app);
        let _ = fs::remove_file(temp);
        assert!(ok && aligned && drags == 0);
    }
}
