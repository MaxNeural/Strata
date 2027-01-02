//! Opt-in end-to-end tests. Only the three child processes we create can
//! receive a simulated badge change or an intentionally displaced rectangle.
//! Live clients never receive a chat action, click or keystroke.
use super::*;

const STOP: usize = 78;
const PAINTED: u32 = WM_APP + 208;

mod acceptance;
mod displays;
mod edges;
mod slide_checks;
mod surfaces;
pub(super) mod work_header;

// Run the release message loop until a requested sidebar frame has actually
// been blitted, or until our deadline. This test never calls poll_clients.
pub(super) unsafe fn pump(app: Box<App>, ms: u32, paint: bool) -> Box<App> {
    let h = app.h;
    assert_ne!(SetTimer(h, STOP, ms.max(10), None), 0);
    let sent = std::cell::Cell::new(false);
    let app = dispatch_messages(app, |m| {
        if m.hwnd != h {
            return true;
        }
        if m.message == WM_TIMER && m.wParam == STOP || m.message == PAINTED {
            return false;
        }
        if paint && !sent.get() && matches!(m.message, DRAW_RAIL | DRAW) {
            sent.set(PostMessageW(h, PAINTED, 0, 0) != 0);
        }
        true
    });
    KillTimer(h, STOP);
    GdiFlush();
    app
}

unsafe fn install() -> (Box<App>, Vec<tests::Fixture>) {
    let mut app = make_host(true);
    app.cfg["combine_tray"] = json!(false);
    app.cfg["compact"] = json!(true);
    let mut owners = vec![];
    for (i, k) in [0, 4, 3].into_iter().enumerate() {
        let (child, mut c) = tests::spawn(201 + i);
        assert_eq!(child.0.id(), pid(c.h));
        c.kind = k;
        assert_eq!(SendMessageW(c.h, tests::CHANGE_BADGE, 2, k as isize), 1);
        app.choose(c);
        app.items[i].watch.check_badges_only();
        let key = app.extra.keys[i].clone();
        app.cfg["notes"][key]["mode"] = json!(1);
        owners.push(child);
    }
    app.selected = 0;
    app.layout(false);
    SetTimer(app.h, 1, 1800, None);
    SetTimer(app.h, 2, 100, None);
    let started = Instant::now();
    app = pump(app, 650, false);
    assert_eq!(app.items.len(), 3);
    // Initial cross-process setup can be delayed when a link or another
    // native test is running. Start latency measurements only once all
    // three sources have provided a valid baseline.
    let ready = |app: &App| {
        app.items
            .iter()
            .all(|v| v.watch.reliable() && v.unread == 0)
    };
    while !ready(&app) && started.elapsed() < Duration::from_secs(3) {
        app = pump(app, 65, false);
    }
    assert!(
        ready(&app),
        "initial statuses (kind, reliable, value): {:?}",
        app.items
            .iter()
            .map(|v| (v.c.kind, v.watch.reliable(), v.unread))
            .collect::<Vec<_>>()
    );
    (app, owners)
}
unsafe fn finish(mut app: Box<App>) {
    for id in [1, 2, 3] {
        KillTimer(app.h, id);
    }
    assert!(app.restore_all());
    app.cleanup();
    DestroyWindow(app.h);
    DestroyIcon(app.icon);
}

unsafe fn change(app: &App, owners: &[tests::Fixture], idx: usize, mode: usize, flags: isize) {
    let v = &app.items[idx];
    assert_eq!(v.c.pid, owners[idx].0.id());
    assert_eq!(pid(v.c.h), owners[idx].0.id());
    assert_eq!(GetParent(v.c.h), v.frame);
    assert_eq!(
        SendMessageW(v.c.h, tests::CHANGE_BADGE, mode, v.c.kind as isize | flags),
        1
    );
}

// Count red pixels on Strata's own avatar margin, independent of the
// unread model or the cached offscreen row. Never read client content here.
unsafe fn lit(app: &App, index: usize) -> bool {
    row_lit(app.h, index, app.on("compact"), app.dpi()).expect("rail is not readable")
}
unsafe fn row_lit(h: HWND, index: usize, compact: bool, d: i32) -> Option<bool> {
    let x = if compact { 24 } else { 28 };
    let top = 76 + 68 * index as i32;
    let dc = GetDC(h);
    if dc.is_null() {
        return None;
    }
    let mut red = 0;
    let mut valid = 0;
    for row in [9, 11, 13, 15] {
        for col in [30, 32, 34, 36, 38, 40] {
            let bgr = GetPixel(dc, (x + col) * d / 96, (top + row) * d / 96);
            if bgr != u32::MAX {
                valid += 1;
                let px = bgr.swap_bytes() >> 8;
                red += usize::from((px >> 16).abs_diff(0xd9) < 6 && (px & 255).abs_diff(0x42) < 6);
            }
        }
    }
    ReleaseDC(h, dc);
    (valid > 0).then_some(red >= 4)
}
// Read the visible marks on Strata's own sidebar, only if it is
// unobstructed. A minimized or covered row is unknown, never a zero.
unsafe fn red_rows(h: HWND, n: usize) -> Option<u32> {
    if n > 32
        || IsWindowVisible(h) == 0
        || IsIconic(h) != 0
        || !GetPropW(h, w("FW.Modal").as_ptr()).is_null()
    {
        return None;
    }
    let d = placement::layout_scale(h);
    let compact = match GetPropW(h, windows_sys::core::w!("Strata.RailDips")) as usize {
        88 => true,
        216 => false,
        _ => return None,
    };
    let mut bits = 0;
    for i in 0..n {
        let mut p = POINT {
            x: (if compact { 60 } else { 64 }) * d / 96,
            y: (76 + 68 * i as i32 + 11) * d / 96,
        };
        if ClientToScreen(h, &mut p) == 0 || WindowFromPoint(p) != h {
            return None;
        }
        if row_lit(h, i, compact, d)? {
            bits |= 1 << i;
        }
    }
    Some(bits)
}
unsafe fn wait_for(
    mut app: Box<App>,
    idx: usize,
    target: (u32, bool),
    max: u64,
) -> (Box<App>, u128) {
    let start = Instant::now();
    loop {
        app = pump(app, 50, true);
        let v = &app.items[idx];
        let actual = (v.unread, v.watch.unknown);
        let elapsed = start.elapsed().as_micros();
        if actual == target
            && v.watch.stale.is_none()
            && !v.watch.provisional()
            && lit(&app, idx) == (target.0 > 0)
        {
            return (app, elapsed);
        }
        assert!(
            elapsed < u128::from(max) * 1000,
            "kind={} target={target:?} state={actual:?} lit={} samples={:?}",
            v.c.kind,
            lit(&app, idx),
            v.watch.samples.last()
        );
    }
}

#[test]
#[ignore = "real dispatch, tray-independent changes in three synthetic clients"]
fn background() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let (mut app, owners) = install();
        let modes = [
            (101, (1, false)),
            (3, (1, true)),
            (109, (9, false)),
            (110, (10, false)),
            (200, (100, false)),
            (102, (2, false)),
            (2, (0, false)),
        ];
        let reps = std::env::var("STRATA_BG_REPS")
            .ok()
            .and_then(|x| x.parse::<usize>().ok())
            .unwrap_or(16)
            .clamp(1, 50);
        for index in [1, 2, 0] {
            app.action(Action::Select((index + 2) % 3));
            app = pump(app, 350, false);
            assert!(app.items[index].parked());
            let mut times = Vec::new();
            for n in 0..reps {
                if n == reps / 2 {
                    app.cfg["compact"] = json!(false);
                    app.layout(false);
                    app = pump(app, 250, false);
                }
                for &(mode, target) in &modes {
                    let before = GetForegroundWindow();
                    let now = Instant::now();
                    change(&app, &owners, index, mode, 0);
                    (app, _) = wait_for(app, index, target, 800);
                    let elapsed = now.elapsed().as_micros();
                    if elapsed > 245_000 {
                        println!(
                            "slow kind={} n={n} mode={mode} elapsed_us={elapsed}",
                            app.items[index].c.kind
                        );
                    }
                    times.push(elapsed);
                    assert!(app.items[index].parked() && GetForegroundWindow() != app.h);
                    assert_ne!(before, app.h);
                    assert!(app
                        .items
                        .iter()
                        .enumerate()
                        .all(|(i, v)| i == index || v.unread == 0));
                }
            }
            times.sort_unstable();
            println!("kind={} background_changes={} missed=0 wrong_account=0 median_us={} p95_us={} max_us={} verified_pixels=true",
                app.items[index].c.kind,times.len(),times[times.len()/2],times[(times.len()*95).div_ceil(100)-1],times.last().unwrap());
            assert!(times[(times.len() * 95).div_ceil(100) - 1] <= 250000);
            app.cfg["compact"] = json!(true);
        }
        finish(app);
    }
}

#[test]
#[ignore = "self-contained stale surface, notice and rail repair checks"]
fn recover() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let (mut app, owners) = install();
        let idx = 1;
        let h = app.items[idx].c.h;
        let prop = |s: &str| GetPropW(h, w(s).as_ptr()) as usize;
        let prints = prop("Strata.Fixture.PrintCount");
        let draws = || prop("Strata.Fixture.Draws");
        assert!(app.items[idx].parked());
        // No dirty rect, no event. Only a targeted request to paint the
        // silent WeCom row can turn its previous zero into a number.
        let before = draws();
        change(&app, &owners, idx, 101, 32);
        let silent;
        (app, silent) = wait_for(app, idx, (1, false), 2600);
        let area = prop("Strata.Fixture.Area");
        let dpi = GetDpiForWindow(h) as usize;
        assert!(area > 0 && area <= (169 * dpi / 96) * (100 * dpi / 96));
        assert!(draws() - before <= 2);
        println!("silent_wecom_us={silent} local_paints={} area_px={area} print_requests={} rail_lit=true",draws()-before,prop("Strata.Fixture.PrintCount")-prints);
        // Corrupt only our synthetic host's red dot. A correct data model
        // alone cannot satisfy this test.
        let dc = GetDC(app.h);
        let brush = CreateSolidBrush(0x777777);
        let d = app.dpi();
        let rect = RECT {
            left: 38 * d / 96,
            top: 147 * d / 96,
            right: 73 * d / 96,
            bottom: 169 * d / 96,
        };
        FillRect(dc, &rect, brush);
        DeleteObject(brush);
        ReleaseDC(app.h, dc);
        assert!(!lit(&app, idx));
        app.verify_badge_surface();
        (app, _) = wait_for(app, idx, (1, false), 300);
        println!("rail_repaired=true");
        change(&app, &owners, idx, 2, 0);
        (app, _) = wait_for(app, idx, (0, false), 480);
        app = pump(app, 480, false);
        let before = draws();
        change(&app, &owners, idx, 109, 16);
        let signalled;
        (app, signalled) = wait_for(app, idx, (9, false), 570);
        println!(
            "value_event_wecom_us={signalled} local_paints={} print_requests={}",
            draws() - before,
            prop("Strata.Fixture.PrintCount") - prints
        );
        assert!(draws() > before && draws() - before <= 2);
        change(&app, &owners, idx, 2, 0);
        (app, _) = wait_for(app, idx, (0, false), 480);
        change(&app, &owners, idx, 2, 64 | 128);
        app = pump(app, 200, false);
        assert!(!lit(&app, idx) && !app.items[idx].watch.provisional());
        change(&app, &owners, idx, 2, 64);
        app = pump(app, 220, false);
        assert!(app.items[idx].watch.provisional() && lit(&app, idx));
        assert!(app.unread_order().is_empty());
        change(&app, &owners, idx, 102, 0);
        (app, _) = wait_for(app, idx, (2, false), 480);
        assert_eq!(app.unread_order(), vec![idx]);
        println!(
            "unrelated_popup_ignored=true wecom_popup_dot=true fabricated_count=false confirmed=2"
        );
        assert_eq!(prints, prop("Strata.Fixture.PrintCount"));
        app.action(Action::Min);
        app.layout(false);
        app = pump(app, 200, false);
        assert!(IsIconic(app.h) != 0);
        change(&app, &owners, idx, 110, 0);
        app = pump(app, 480, false);
        assert_eq!(app.items[idx].unread, 10);
        ShowWindow(app.h, SW_SHOWNOACTIVATE);
        app.layout(false);
        app = pump(app, 280, false);
        assert!(app.items[idx].parked() && app.items[idx].unread == 10 && lit(&app, idx));
        println!("minimized=10 shown_on_restore=true still_parked=true");
        finish(app);
    }
}

#[test]
#[ignore = "three parked clients with intentionally stale native backing"]
fn stale_rails() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let (mut app, owners) = install();
        for i in [1, 2, 0] {
            app.action(Action::Select((i + 2) % 3));
            app = pump(app, 475, false);
            assert!(app.items[i].parked());
            let h = app.items[i].c.h;
            let prop = |s: &str| GetPropW(h, w(s).as_ptr()) as usize;
            let draws = || prop("Strata.Fixture.Draws");
            let prints = prop("Strata.Fixture.PrintCount");
            let before = draws();
            change(&app, &owners, i, 101, 32);
            let silent;
            (app, silent) = wait_for(app, i, (1, false), 2600);
            let area = prop("Strata.Fixture.Area");
            let dpi = GetDpiForWindow(h) as usize;
            assert!(area > 0 && area <= (169 * dpi / 96) * (100 * dpi / 96));
            assert!((1..=2).contains(&(draws() - before)));
            app = pump(app, 480, false);
            let increment;
            for _ in 0..15 {
                change(&app, &owners, i, 102, 16);
            }
            (app, increment) = wait_for(app, i, (2, false), 550);
            app = pump(app, 480, false);
            change(&app, &owners, i, 2, 16);
            let clear;
            (app, clear) = wait_for(app, i, (0, false), 550);
            assert_eq!(prints, prop("Strata.Fixture.PrintCount"));
            assert!(app.items[i].parked() && !lit(&app, i));
            assert!((3..=4).contains(&(draws() - before)));
            println!("kind={} silent_us={silent} increment_us={increment} clear_us={clear} events=16 local_paints={} area_px={area} print_requests=0",app.items[i].c.kind,draws()-before);
        }
        finish(app);
    }
}

// Observe only one public indicator per client and the number of flagged
// accounts in Strata's own caption. No screenshots, titles or message text
// are persisted. Nothing here enables, reveals or repaints a native window.
#[test]
#[ignore = "passive aggregate observation of a running Strata"]
fn passive() {
    unsafe {
        init();
        let main = FindWindowW(w(CLASS).as_ptr(), null());
        assert!(!main.is_null(), "no running Strata");
        let mut list = (pid(main), Vec::<(usize, HWND)>::new());
        EnumWindows(Some(collect_hosted), &mut list as *mut _ as _);
        assert!(!list.1.is_empty());
        let mut workers: Vec<_> = list
            .1
            .into_iter()
            .map(|(k, h)| (k, h, pid(h), badge::Sampler::default(), None))
            .collect();
        let duration = std::env::var("STRATA_CHECK_SECONDS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(5)
            .clamp(1, 1200);
        let interval = std::env::var("STRATA_CHECK_MS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(950)
            .clamp(200, 2000);
        let start = Instant::now();
        let (mut full, mut agree, mut rises, mut ticks) = (0, 0, 0, 0);
        let mut previous = None;
        let mut wecom_since = None;
        let mut wecom_rises = 0;
        loop {
            if IsWindow(main) == 0 || pid(main) != list.0 {
                break;
            }
            let mut total = Some(0usize);
            let mut changes = false;
            for (k, h, id, sampler, last) in &mut workers {
                let parked = GetAncestor(*h, GA_ROOT) != main;
                let valid = pid(*h) == *id && pid(GetParent(*h)) == list.0;
                let count = valid
                    .then(|| sampler.read(*h, *k, None, false, Default::default(), true))
                    .flatten()
                    .and_then(|o| o.count);
                let on = count.map(|n| n != 0);
                let current = (parked, count);
                if *last != Some(current) {
                    if *k == 4 {
                        if parked {
                            let at = wecom_since.get_or_insert_with(Instant::now);
                            let root = GetAncestor(*h, GA_ROOT);
                            let mut alpha = 255;
                            let mut flags = 0;
                            let inside = !MonitorFromWindow(*h, MONITOR_DEFAULTTONULL).is_null();
                            let hidden = pid(root) == list.0
                                && GetLayeredWindowAttributes(
                                    root,
                                    null_mut(),
                                    &mut alpha,
                                    &mut flags,
                                ) != 0
                                && flags & LWA_ALPHA != 0
                                && alpha == 0
                                && GetForegroundWindow() != root;
                            let rise = *last == Some((true, Some(0))) && on == Some(true);
                            wecom_rises += usize::from(rise);
                            println!("wecom_parked_ms={} on_monitor={inside} transparent={hidden} rise={rise}", at.elapsed().as_millis());
                        } else {
                            wecom_since = None;
                        }
                    }
                    println!(
                        "ms={} kind={k} parked={parked} badge={on:?}",
                        start.elapsed().as_millis()
                    );
                    if *last == Some((true, Some(0))) && parked && on == Some(true) {
                        rises += 1;
                    }
                    *last = Some(current);
                    changes = true;
                }
                total = total.zip(on).map(|(sum, n)| sum + usize::from(n));
            }
            let mut text = [0u16; 96];
            let len = GetWindowTextW(main, text.as_mut_ptr(), text.len() as i32);
            let title = String::from_utf16_lossy(&text[..len.max(0) as usize]);
            let shown = (0..=workers.len()).find(|&n| {
                if n == 0 {
                    title == TITLE
                } else {
                    title == format!("Strata · {n} 个窗口有未读消息")
                }
            });
            let rows = red_rows(main, workers.len());
            if changes || previous != Some((total, shown, rows)) {
                println!(
                    "ms={} sources={total:?} host={shown:?} red_rows={rows:?}",
                    start.elapsed().as_millis()
                );
                previous = Some((total, shown, rows));
            }
            if total.is_some() && shown.is_some() {
                full += 1;
                agree += usize::from(total == shown);
            }
            ticks += 1;
            if start.elapsed().as_secs() >= duration {
                break;
            }
            std::thread::sleep(Duration::from_millis(interval));
        }
        println!(
            "clients={} intervals={ticks} comparable={full} agreed={agree} parked_rises={rises} wecom_rises={wecom_rises}",
            workers.len()
        );
        assert!(ticks > 0);
    }
}

// Diagnose mismatches between the DPI of a parked WeChat HWND and the
// painted navigation column, without saving pixels or reading conversations.
#[test]
#[ignore = "read-only DingTalk account header on a running Strata"]
fn ding_portrait() {
    unsafe {
        init();
        let main = FindWindowW(w(CLASS).as_ptr(), null());
        assert!(!main.is_null());
        let mut list = (pid(main), Vec::<(usize, HWND)>::new());
        EnumWindows(Some(collect_hosted), &mut list as *mut _ as _);
        let mut seen = 0;
        for (k, h) in list.1 {
            if k != 3 || pid(GetParent(h)) != list.0 {
                continue;
            }
            let region = access::profile(h, pid(h), k).and_then(|p| p.region);
            let nav = access::Navigation::default();
            let image = badge::read(h, k, None, true, nav, true).unwrap();
            let cached = badge::read(h, k, region, true, nav, true).unwrap();
            println!(
                "ding ui_region={region:?} initial={:?} refresh={:?} count={:?}/{:?}",
                image.avatar_area, cached.avatar_area, image.count, cached.count
            );
            for area in [image.avatar_area, cached.avatar_area] {
                let [_, y, size] = area.expect("no avatar detected");
                assert!(y + size / 2 < 48, "expected the upper account portrait");
            }
            seen += 1;
        }
        assert!(seen > 0);
    }
}

#[test]
#[ignore = "read-only WeChat rail geometry on a running Strata"]
fn rail_scale() {
    unsafe {
        init();
        let main = FindWindowW(w(CLASS).as_ptr(), null());
        assert!(!main.is_null());
        let mut list = (pid(main), Vec::<(usize, HWND)>::new());
        EnumWindows(Some(collect_hosted), &mut list as *mut _ as _);
        let mut seen = 0;
        for (k, h) in list.1 {
            if k != 0 || pid(GetParent(h)) != list.0 {
                continue;
            }
            let d = GetDpiForWindow(h).clamp(96, 480) as usize;
            let base = GetDpiForWindow(main) as usize;
            let mul = |x: usize| (x * d + 48) / 96;
            let area = [0, 0, mul(76) as i32, mul(134) as i32];
            let parked = GetAncestor(h, GA_ROOT) != main;
            let good = badge::small_area(h, area, |pixels, width, rows| {
                let sample = vision::inspect_region(
                    pixels,
                    width,
                    rows,
                    d,
                    k,
                    None,
                    true,
                    Default::default(),
                );
                let at = |x: usize, y: usize| pixels[mul(y) * width + mul(x)];
                let diff = |a: u32, b: u32| {
                    [0, 8, 16]
                        .iter()
                        .any(|s| ((a >> s) & 255).abs_diff((b >> s) & 255) > 20)
                };
                let edge = (47..75)
                    .find(|&x| (37..130).filter(|&y| diff(at(x - 1, y), at(x, y))).count() > 78);
                let band = |top: usize, bottom: usize| {
                    (top..bottom)
                        .filter(|&y| (10..54).filter(|&x| diff(at(3, y), at(x, y))).count() >= 5)
                        .count()
                };
                println!("wechat parked={parked} host_dpi={base} client_dpi={d} rail_edge_dip={edge:?} avatar_ok={} icon_band_rows={} avatar_band_rows={} badge_available={}",sample.avatar.len()==1600,band(68,108),band(13,62),sample.count.is_some());
                true
            });
            if good {
                seen += 1;
            }
        }
        assert!(seen > 0);
    }
}

// Manual OS-input test on a disposable fixture. Record only messages
// belonging to our own synthetic title bar, never global input or keys.
#[test]
#[ignore = "visible mock window; drag the caption to verify native input"]
fn pointer_drag() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let (owner, mut c) = tests::spawn(201);
        c.kind = 4;
        assert_eq!(owner.0.id(), pid(c.h));
        // Use the same taskbar-visible style as the deployed application.
        let mut app = make_host_with_style(false, 0);
        let temp = std::env::temp_dir().join(format!(
            "Strata-fixture-pointer-{}.json",
            GetCurrentProcessId()
        ));
        assert!(!temp.exists());
        app.path = temp.clone();
        app.cfg["combine_tray"] = json!(false);
        app.cfg["badge"] = json!(false);
        let h = app.h;
        app.choose(c);
        app.layout(true);
        app = pump(app, 330, false);
        let frame = app.items[0].frame;
        let child = app.items[0].c.h;
        let base = rect_of(h);
        let old = std::cell::Cell::new(base);
        let pressed = std::cell::Cell::new(false);
        let moved = std::cell::Cell::new(false);
        let ended = std::cell::Cell::new(None::<Instant>);
        let start = Instant::now();
        let limit = std::env::var("STRATA_CHECK_SECONDS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(80)
            .clamp(10, 150);
        SetTimer(h, STOP, 45, None);
        println!(
            "ready pid={} rect={base:?} host_dpi={} foreground={} fixture=wecom",
            GetCurrentProcessId(),
            app.dpi(),
            GetForegroundWindow() == h
        );
        app = dispatch_messages(app, |m| {
            if m.hwnd != h {
                return true;
            }
            let t = start.elapsed();
            let rect = rect_of(h);
            if rect != old.get() {
                println!(
                    "ms={} host={rect:?} frame={:?} child={:?}",
                    t.as_millis(),
                    rect_of(frame),
                    rect_of(child)
                );
                old.set(rect);
                moved.set(true);
            }
            if matches!(m.message, WM_NCLBUTTONDOWN | WM_LBUTTONDOWN) {
                pressed.set(true);
            }
            let release = matches!(m.message, WM_NCLBUTTONUP | WM_LBUTTONUP);
            if matches!(
                m.message,
                WM_NCLBUTTONDOWN
                    | WM_LBUTTONDOWN
                    | WM_NCLBUTTONUP
                    | WM_LBUTTONUP
                    | WM_NCLBUTTONDBLCLK
                    | WM_CAPTURECHANGED
                    | WM_CANCELMODE
            ) || pressed.get() && matches!(m.message, WM_MOUSEMOVE | WM_NCMOUSEMOVE)
                || m.message == EVENT && m.wParam == WM_EXITSIZEMOVE as usize
            {
                println!(
                    "ms={} msg=0x{:x} hit={} relative={:?} captured={} fg={}",
                    t.as_millis(),
                    m.message,
                    m.wParam,
                    [m.pt.x - rect[0], m.pt.y - rect[1]],
                    GetCapture() == h,
                    GetForegroundWindow() == h
                );
            }
            if release {
                pressed.set(false);
                ended.set(Some(Instant::now()));
            }
            t.as_secs() < limit
                && !(moved.get()
                    && ended
                        .get()
                        .is_some_and(|at| at.elapsed().as_millis() > 1100))
        });
        KillTimer(h, STOP);
        let ok = moved.get() && exact(&app, 0) && GetCapture() != h && !app.extra.motion.active;
        println!(
            "pointer_drag moved={} fit={} released={} end={:?}",
            moved.get(),
            exact(&app, 0),
            GetCapture() != h,
            rect_of(h)
        );
        finish(app);
        let _ = fs::remove_file(temp);
        assert!(ok);
    }
}

unsafe fn exact(app: &App, idx: usize) -> bool {
    let v = &app.items[idx];
    let f = rect_of(v.frame);
    let c = rect_of(v.c.h);
    if GetParent(v.c.h) != v.frame || f != c {
        return false;
    }
    if v.parked() {
        return v.safely_parked();
    }
    let mut pt = POINT { x: 0, y: 0 };
    let mut r: RECT = zeroed();
    ClientToScreen(app.h, &mut pt);
    GetClientRect(app.h, &mut r);
    let d = app.dpi();
    f == [
        pt.x + app.side() * d / 96,
        pt.y + v.chrome.profile.frame_top(d),
        pt.x + r.right,
        pt.y + r.bottom,
    ]
}

unsafe fn caption_grid(app: &App, real: bool) -> bool {
    let v = &app.items[app.selected];
    let f = rect_of(v.frame);
    let mut pt = POINT { x: 0, y: 0 };
    ClientToScreen(app.h, &mut pt);
    let d = app.dpi();
    let mask = CreateRectRgn(0, 0, 0, 0);
    if mask.is_null() {
        return false;
    }
    let mut ok = GetWindowRgn(v.frame, mask) > 1;
    let mut bounds: RECT = zeroed();
    GetRgnBox(mask, &mut bounds);
    // Use the per-monitor caller's physical units. A system-aware child
    // can have the correct outer rectangle but a half-size visible region.
    let width = f[2] - f[0];
    let height = f[3] - f[1];
    let margin = 32 * d / 96;
    ok &= PtInRegion(mask, width - margin, height - margin) != 0
        && PtInRegion(mask, margin, height - margin) != 0
        && PtInRegion(mask, width - margin, height / 2) != 0;
    if !ok {
        println!(
            "client={}x{} mask={:?}",
            width,
            height,
            [bounds.left, bounds.top, bounds.right, bounds.bottom]
        );
    }
    let profile = v.chrome.profile;
    let title = chrome::Title::window(app.h, profile, width, d);
    let holes = title.holes();
    let in_host = |x: i32, y: i32| {
        y < f[1] - pt.y
            || holes.iter().any(|&[l, t, r, b]| {
                x >= l && x < r && (pt.y + y - f[1]) >= t && (pt.y + y - f[1]) < b
            })
    };
    let (mut hits, mut native, mut routed, mut misses) = (0usize, 0usize, 0usize, 0);
    let foreground = GetForegroundWindow() == app.h;
    let mut routed_blanks = 0;
    let mut routed_controls = 0;
    let mut check = |x: i32, y: i32, host: bool, hit_code: u32| {
        let on_screen = POINT {
            x: f[0] + x,
            y: pt.y + y,
        };
        let lp = ((on_screen.y as u16 as isize) << 16) | (on_screen.x as u16 as isize);
        let hit = SendMessageW(app.h, WM_NCHITTEST, 0, lp);
        let yy = on_screen.y - f[1];
        let exposed = yy < 0 || PtInRegion(mask, x, yy) == 0;
        let target = if real && foreground {
            WindowFromPoint(on_screen)
        } else {
            null_mut()
        };
        let correct = if host {
            target == app.h
        } else if real && foreground && profile == chrome::Profile::WeCom {
            // Check against the native client's own current layout, including
            // the optional icon and any changes to the conversation list width.
            let mut response = 0;
            let got_response = SendMessageTimeoutW(
                v.c.h,
                WM_NCHITTEST,
                0,
                lp,
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                100,
                &mut response,
            ) != 0;
            if !got_response {
                false
            } else if matches!(
                response as u32,
                HTCAPTION | HTTOP | HTLEFT | HTRIGHT | HTTOPLEFT | HTTOPRIGHT
            ) {
                routed_blanks += 1;
                v.is_work_header(target)
                    && SendMessageW(target, WM_NCHITTEST, 0, lp) == HTCAPTION as isize
            } else {
                routed_controls += 1;
                target == v.c.h || !target.is_null() && IsChild(v.c.h, target) != 0
            }
        } else {
            target == v.c.h || !target.is_null() && IsChild(v.c.h, target) != 0
        };
        if real && foreground && correct {
            routed += 1
        }
        if host {
            hits += 1
        } else {
            native += 1
        }
        if exposed != host || hit != hit_code as isize || real && foreground && !correct {
            if misses < 4 {
                println!("caption_miss {profile:?} ({x},{y}) expected_host={host} exposed={exposed} expected_hit={hit_code} actual_hit={hit} real={real} os_correct={correct}");
            }
            misses += 1
        }
    };
    let px = |n| n * d / 96;
    for x in (px(18)..width - px(110)).step_by(47) {
        for dip in [8, 12, 16, 20, 24, 26] {
            let y = px(dip);
            let hit = if title.draggable(x, y) {
                HTCAPTION
            } else {
                HTCLIENT
            };
            check(x, y, in_host(x, y), hit);
        }
    }
    // Standalone expectations, independent of the rectangles generated above.
    let scale = GetDpiForWindow(app.h) as i32;
    let n = |dip| dip * scale / 96;
    match profile {
        chrome::Profile::WeCom => {
            for x in [26, 183, 224, 365, 390] {
                check(n(x), n(19), false, HTCLIENT);
            }
            for (x, y) in [
                (184, 9),
                (26, 36),
                (224, 34),
                (365, 35),
                (410, 38),
                (478, 36),
            ] {
                if n(x) < width - n(110) {
                    check(n(x), n(y), in_host(n(x), n(y)), HTCLIENT);
                }
            }
        }
        chrome::Profile::Ding => {
            for x in [n(27), width / 2, width - n(140)] {
                check(x, n(20), false, HTCLIENT);
            }
        }
        _ => check(width / 2, px(45), false, HTCLIENT),
    }
    if profile.fused() && IsZoomed(app.h) == 0 {
        check(px(40), 1, true, HTTOP);
        check(width / 2, 1, true, HTTOP);
    }
    for pos in [18, 54, 90] {
        check(
            width - px(pos),
            px(profile.button_height() / 2),
            true,
            HTCLIENT,
        );
    }
    DeleteObject(mask);
    if profile == chrome::Profile::WeCom && real {
        println!("wecom_draggable={routed_blanks} native_controls={routed_controls}");
        ok &= routed_blanks > 0 && routed_controls > 0;
    }
    ok &= hits > 0 && native > 0 && misses == 0 && (!real || foreground && routed == hits + native);
    println!("kind={} profile={profile:?} host_points={hits} native_points={native} routed={routed} checked_os={real} toolbar_and_buttons={ok}",v.c.kind);
    ok
}

#[test]
#[ignore = "three owned processes, both rail widths, forced child drift"]
fn pinning() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let (mut app, owners) = install();
        let base = rect_of(app.h);
        for i in 0..3 {
            app.action(Action::Select(i));
            app = pump(app, 230, false);
            let h = app.items[i].c.h;
            assert_eq!(pid(h), owners[i].0.id());
            let f = rect_of(app.items[i].frame);
            let dims = (f[2] - f[0], f[3] - f[1]);
            assert!(exact(&app, i));
            assert!(caption_grid(&app, false));
            for (x, y, w, hg) in [
                (107, 87, 0, 0),
                (-7, -29, -63, -35),
                (0, 0, -152, -118),
                (18, 11, 138, 20),
                (128, 459, 0, 0),
                (91, 567, 0, 0),
            ] {
                assert_eq!(pid(h), owners[i].0.id());
                assert_ne!(
                    SetWindowPos(
                        h,
                        null_mut(),
                        x,
                        y,
                        dims.0 + w,
                        dims.1 + hg,
                        SWP_NOACTIVATE | SWP_NOZORDER
                    ),
                    0
                );
                assert_ne!(rect_of(h), f);
                app = pump(app, 235, false);
                assert!(
                    exact(&app, i),
                    "kind={} child={:?} frame={f:?}",
                    app.items[i].c.kind,
                    rect_of(h)
                );
                assert_eq!(rect_of(app.h), base);
                assert!(!app.items[i].work_repaint_pending());
            }
            app.cfg["compact"] = json!(!app.on("compact"));
            app.layout(false);
            app = pump(app, 240, false);
            assert!(caption_grid(&app, false) && exact(&app, i));
            println!(
                "kind={} corrected=6 origin_zero=true host_unchanged=true",
                app.items[i].c.kind
            );
        }
        // A stale location event must be ignored after an account is detached.
        assert!(app.restore_all());
        app.align_clients(None);
        for child in &owners {
            assert!(child.0.id() > 0);
        }
        finish(app);
    }
}

unsafe fn drag(mut app: Box<App>, fraction: i32, dx: i32, dy: i32) -> (Box<App>, bool) {
    let h = app.h;
    let r = rect_of(h);
    let d = app.dpi();
    let x0 = r[0] + app.side() * d / 96;
    let profile = app.caption_profile();
    let title = chrome::Title::window(h, profile, r[2] - x0, d);
    let [l, _, right, _] = title.holes()[2];
    let x = if fraction == 4 || (profile.fused() && right <= l) {
        r[0] + 32 * d / 96
    } else if profile.fused() {
        x0 + l + (right - l) * fraction / 100
    } else {
        x0 + (r[2] - x0 - 110 * d / 96) * fraction / 100
    };
    let p = POINT {
        x,
        y: r[1] + 17 * d / 96,
    };
    if GetForegroundWindow() != h
        || WindowFromPoint(p) != h
        || GetAsyncKeyState(VK_LBUTTON as i32) < 0
    {
        println!(
            "drag={fraction} rejected foreground={} exposed={} mouse_busy={}",
            GetForegroundWindow() == h,
            WindowFromPoint(p) == h,
            GetAsyncKeyState(VK_LBUTTON as i32) < 0
        );
        return (app, false);
    }
    let mut cap = caption::Caption::default();
    let lp = ((p.y as u16 as isize) << 16) | (p.x as u16 as isize);
    let hit = SendMessageW(h, WM_NCHITTEST, 0, lp);
    let down = MSG {
        hwnd: h,
        message: WM_NCLBUTTONDOWN,
        wParam: hit as usize,
        lParam: lp,
        pt: p,
        ..zeroed()
    };
    if hit != HTCAPTION as isize || !cap.begin(&mut app, &down) {
        println!(
            "drag={fraction} rejected hit={hit} captured={} fg={} zoom={} rect={r:?}",
            !GetCapture().is_null(),
            GetForegroundWindow() == h,
            IsZoomed(h) != 0
        );
        return (app, false);
    }
    let drop = MSG {
        hwnd: h,
        message: WM_LBUTTONUP,
        pt: POINT {
            x: p.x + dx,
            y: p.y + dy,
        },
        ..zeroed()
    };
    app = desktop::during(app, || {
        cap.track(h, &drop);
    });
    app = pump(app, 90, false);
    let desired = [r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy];
    let client = &app.items[app.selected];
    let fit = exact(&app, app.selected);
    let ok = rect_of(h) == desired && fit;
    println!("drag={fraction} target={desired:?} host={:?} frame={:?} child={:?} fit={fit} motion={} dpi={d} frame_dpi={} client_dpi={}",rect_of(h),rect_of(client.frame),rect_of(client.c.h),app.extra.motion.active,GetDpiForWindow(client.frame),GetDpiForWindow(client.c.h));
    (app, ok)
}

#[test]
#[ignore = "explicit real three-client positioning and caption cycle"]
fn real_pinning() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let before = standalone_clients();
        let interactive = std::env::var_os("STRATA_FRAME_FOREGROUND").is_some();
        let mut app = if interactive {
            make_host_with_style(false, WS_EX_APPWINDOW)
        } else {
            test_host()
        };
        let h = app.h;
        let base = rect_of(h);
        for (c, _) in &before {
            app.choose(c.clone());
            app.layout(true);
            app = pump(app, 420, false);
        }
        let mut ok = app.items.len() == before.len();
        SetTimer(h, 2, 100, None);
        if interactive {
            println!("ready for caption checks");
            let started = Instant::now();
            while GetForegroundWindow() != h && started.elapsed() < Duration::from_secs(20) {
                app = pump(app, 100, false);
            }
        }
        for i in 0..app.items.len() {
            let kind = app.items[i].c.kind;
            for compact in [true, false] {
                app.cfg["compact"] = json!(compact);
                app.action(Action::Select(i));
                app = pump(app, 370, false);
                if kind == 4 {
                    app = work_header::settled(app);
                }
                let grid = caption_grid(&app, true);
                let orig = exact(&app, i);
                // Exercise real 200% (or current system scale) sidebar
                // rendering without activating or opening a conversation.
                for (slot, item) in app.items.iter().enumerate() {
                    if item.watch.reliable()
                        && !item.watch.provisional()
                        && item.watch.stale.is_none()
                    {
                        let positive = item.unread > 0;
                        let drawn = lit(&app, slot);
                        println!(
                            "live_kind={} parked={} positive={positive} sidebar={drawn} dpi={}",
                            item.c.kind,
                            item.parked(),
                            app.dpi()
                        );
                        ok &= positive == drawn;
                    }
                }
                let mut moved = 0;
                for (part, dx, dy) in [(4, 34, 21), (50, -17, -9), (96, -17, -12)] {
                    let good;
                    (app, good) = drag(app, part, dx, dy);
                    moved += usize::from(good);
                }
                println!(
                    "kind={kind} compact={compact} hit={grid} fit={orig} header_drags={moved}/3"
                );
                ok &= grid && orig && moved == 3;
                if kind == 4 {
                    let held;
                    (app, held) = work_header::held_moves(app);
                    ok &= held;
                }
            }
            let mut during = 0;
            let child = app.items[i].c.h;
            let frame = app.items[i].frame;
            let width = base[2] - base[0];
            let height = base[3] - base[1];
            let resize = |w, ht| {
                SetWindowPos(
                    h,
                    null_mut(),
                    base[0],
                    base[1],
                    w,
                    ht,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )
            };
            let mut last = rect_of(frame);
            app = desktop::during(app, || {
                SendMessageW(h, WM_ENTERSIZEMOVE, 0, 0);
                for j in 1..=15 {
                    resize(width - j * 6, height - j * 3);
                    let t = Instant::now();
                    while t.elapsed() < Duration::from_millis(21) {
                        let mut msg = zeroed();
                        if PeekMessageW(&mut msg, h, WM_TIMER, WM_TIMER, PM_REMOVE) != 0 {
                            DispatchMessageW(&msg);
                        }
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    let r = rect_of(frame);
                    if r != last && rect_of(child) == r {
                        during += 1;
                        last = r;
                    }
                }
                SendMessageW(h, WM_EXITSIZEMOVE, 0, 0);
            });
            app = pump(app, 390, false);
            let end = exact(&app, i) && rect_of(frame)[2] == base[2] - 90;
            ShowWindow(h, SW_MAXIMIZE);
            app = pump(app, 450, false);
            let max = IsZoomed(h) != 0 && exact(&app, i);
            ShowWindow(h, SW_RESTORE);
            app = pump(app, 400, false);
            let restore = IsZoomed(h) == 0 && exact(&app, i);
            resize(width, height);
            app = pump(app, 300, false);
            let normal = exact(&app, i);
            println!("kind={kind} live_resize_updates={during} release_fit={end} maximize_fit={max} restore_fit={restore} base_fit={normal} child_rect={:?} container={:?}",rect_of(child),rect_of(frame));
            ok &= during > 0 && end && max && restore && normal;
        }
        while !app.restore_all() {
            settle(&mut app, 250);
        }
        settle(&mut app, 650);
        finish(app);
        for (c, state) in &before {
            ok &= State::get(c).is_some_and(|s| state.compare(&s, c.kind));
        }
        assert!(ok, "check real caption, motion or restore results");
    }
}
