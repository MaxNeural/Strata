//! Cross-monitor tests move only a Strata test host. The pointer, keyboard,
//! chat editors, real settings and the machine's scale settings are untouched.
use super::*;

#[derive(Clone, Copy)]
struct Screen {
    monitor: HMONITOR,
    work: RECT,
    dpi: i32,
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
        });
    }
    1
}
unsafe fn screens() -> Vec<Screen> {
    let mut v: Vec<Screen> = vec![];
    EnumDisplayMonitors(null_mut(), null(), Some(screen), &mut v as *mut _ as _);
    v.sort_by_key(|m| m.dpi);
    for s in &v {
        println!(
            "monitor dpi={} work={}x{} origin={},{}",
            s.dpi,
            s.work.right - s.work.left,
            s.work.bottom - s.work.top,
            s.work.left,
            s.work.top
        );
    }
    v
}

unsafe fn visit(mut app: Box<App>, s: Screen) -> (Box<App>, bool) {
    let h = app.h;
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
    app = desktop::during(app, || {
        SendMessageW(h, WM_ENTERSIZEMOVE, 0, 0);
        for p in 1..=12 {
            applied &= move_to.apply(
                h,
                POINT {
                    x: start.x + (target.x - r.left) * p / 12,
                    y: start.y + (target.y - r.top) * p / 12,
                },
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        SendMessageW(h, WM_EXITSIZEMOVE, 0, 0);
    });
    app = pump(app, 375, false);
    let moved = MonitorFromWindow(h, MONITOR_DEFAULTTONULL) == s.monitor
        && GetDpiForWindow(h) as i32 == s.dpi
        && exact(&app, app.selected);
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
    app = desktop::during(app, || {
        SendMessageW(h, WM_ENTERSIZEMOVE, 0, 0);
        for p in 1..=10 {
            let dx = goal_w - (base.right - base.left);
            let dy = goal_h - (base.bottom - base.top);
            applied &= border.apply(
                h,
                POINT {
                    x: initial.x + dx * p / 10,
                    y: initial.y + dy * p / 10,
                },
            );
            std::thread::sleep(Duration::from_millis(8));
        }
        SendMessageW(h, WM_EXITSIZEMOVE, 0, 0);
    });
    app = pump(app, 400, false);
    let hosted = app.items.get(app.selected).map(|v| v.c.kind);
    let aligned = exact(&app, app.selected);
    let chrome = caption_grid(&app, false);
    let actual = rect_of(h);
    let resized = actual != [base.left, base.top, base.right, base.bottom]
        && actual[2] - actual[0] == goal_w
        && actual[3] - actual[1] == goal_h;
    let ok = applied && aligned && chrome && moved && resized;
    println!("client={hosted:?} target_dpi={} host_dpi={} layout_dpi={} move_exact={moved} resized={resized} resize_exact={aligned} header={chrome} ok={ok}",s.dpi,GetDpiForWindow(h),app.dpi());
    (app, ok)
}

unsafe fn exercise(mut app: Box<App>, displays: &[Screen]) -> (Box<App>, bool) {
    let mut ok = !displays.is_empty() && !app.items.is_empty();
    for i in 0..app.items.len() {
        app.action(Action::Select(i));
        app = pump(app, 285, false);
        for &display in displays.iter().chain(displays.first()) {
            let pass;
            (app, pass) = visit(app, display);
            ok &= pass;
        }
    }
    (app, ok)
}

#[test]
#[ignore = "move managed fixtures across physical displays with native DPI changes"]
fn switch_screens() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let displays = screens();
        let (app, _children) = install();
        let (app, ok) = exercise(app, &displays);
        finish(app);
        assert!(ok);
    }
}

unsafe fn actual(idle: bool) {
    init();
    let _com = notify::Apartment::enter();
    let displays = screens();
    let before = standalone_clients();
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
        (app, pass) = exercise(app, &displays);
        ok &= pass;
    }
    while !app.restore_all() {
        settle(&mut app, 350);
    }
    settle(&mut app, 650);
    finish(app);
    for (c, state) in &before {
        let same = State::get(c).is_some_and(|s| state.compare(&s, c.kind));
        println!("kind={} restored={same}", c.kind);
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
