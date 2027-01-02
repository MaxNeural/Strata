//! Opt-in native integration checks. Not compiled into the distributed application.
//! Never log a window title, conversation, account identifier or client image.
use super::*;
mod capture_checks;
mod mounted_checks;

unsafe fn init() {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    SetThreadDpiHostingBehavior(DPI_HOSTING_BEHAVIOR_MIXED);
}

unsafe fn client_kind(h: HWND) -> Option<usize> {
    let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid(h));
    if p.is_null() {
        return None;
    }
    let mut raw = [0u16; 1024];
    let mut len = raw.len() as u32;
    let ok = QueryFullProcessImageNameW(p, 0, raw.as_mut_ptr(), &mut len);
    CloseHandle(p);
    if ok == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&raw[..len as usize]);
    let exe = path.rsplit('\\').next()?;
    [0, 3, 4]
        .into_iter()
        .find(|&k| APPS[k].1.split(';').any(|e| e.eq_ignore_ascii_case(exe)))
}

unsafe extern "system" fn inspect(h: HWND, child: LPARAM) -> BOOL {
    let (w, ht) = detect::normal_size(h);
    if (w < 180 || ht < 180) && (child != 0 || client_kind(h) != Some(3)) {
        return 1;
    }
    if child == 0
        && (detect::class(h) == CLASS
            || detect::class(h) == "FocusWindow.Rust.Host.01"
            || detect::class(h) == "Static" && !GetWindow(h, GW_CHILD).is_null())
    {
        EnumChildWindows(h, Some(inspect), 1);
    }
    if child != 0 && pid(h) == pid(GetParent(h)) {
        return 1;
    }
    let Some(kind) = client_kind(h) else { return 1 };
    let cls = detect::class(h);
    let mut buf = [0u16; 192];
    let len = GetWindowTextW(h, buf.as_mut_ptr(), 192);
    let title = String::from_utf16_lossy(&buf[..len.max(0) as usize]);
    let accept = detect::primary(kind, &cls, &title, (w, ht));
    if kind == 3 && child == 0 {
        let owner = GetWindow(h, GW_OWNER);
        if cls.starts_with("Standard")
            || cls == "DuiShadowWnd"
            || w >= 500
            || cls.contains("Main")
            || cls.contains("Tray")
        {
            println!("ding cls={} style={:x} ex={:x} ownerClass={} rootClass={} children={} titlehint={} exact={}",cls,GetWindowLongW(h,GWL_STYLE),GetWindowLongW(h,GWL_EXSTYLE), detect::class(owner),detect::class(GetAncestor(h,GA_ROOT)),!GetWindow(h,GW_CHILD).is_null(),title.starts_with("钉钉") || title.to_ascii_lowercase().starts_with("dingtalk"),matches!(title.as_str(),"钉钉"|"DingTalk"));
        } else if w < 180 || ht < 180 {
            return 1;
        }
    }
    if cls.ends_with("ShadowWnd") && w > 700 {
        let owner = GetWindow(h, GW_OWNER);
        let root = GetAncestor(owner, GA_ROOT);
        if !owner.is_null() && IsWindow(owner) != 0 {
            println!("{} shadow.owner={} owner.size={:?} visible={} child={} standalone={} root={} root.visible={}", APPS[kind].0,detect::class(owner),detect::normal_size(owner),IsWindowVisible(owner)!=0,GetWindowLongW(owner,GWL_STYLE) as u32 & WS_CHILD!=0,GetParent(owner).is_null(),detect::class(root),IsWindowVisible(root)!=0);
        }
    }
    if kind != 3 && !accept && IsWindowVisible(h) == 0 && !(w >= 700 && cls.ends_with("ShadowWnd"))
    {
        return 1;
    }
    let cls = if cls.len() < 72
        && cls
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
    {
        cls.as_str()
    } else {
        "other"
    };
    println!("{} class={} size={}x{} dpi={} visible={} owner={} tool={} nested={} title={} primary={} hung={}",
        APPS[kind].0, cls,w,ht,GetDpiForWindow(h),IsWindowVisible(h)!=0,!GetWindow(h,GW_OWNER).is_null(),GetWindowLongW(h,GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW!=0,child!=0,if title==APPS[kind].0{"platform"}else if title.is_empty(){"empty"}else{"other"},accept,IsHungAppWindow(h)!=0);
    1
}

#[test]
#[ignore = "manual, read-only inventory of the local desktop"]
fn survey() {
    unsafe {
        init();
        EnumWindows(Some(inspect), 0);
        let available = scan(false);
        for k in [0, 3, 4] {
            let found: Vec<_> = available.iter().filter(|c| c.kind == k).collect();
            for c in &found {
                if let Some(state) = State::get(c) {
                    let ctx = GetWindowDpiAwarenessContext(c.h);
                    let mut info: MONITORINFO = zeroed();
                    info.cbSize = size_of::<MONITORINFO>() as _;
                    GetMonitorInfoW(MonitorFromWindow(c.h, MONITOR_DEFAULTTONEAREST), &mut info);
                    let r = info.rcWork;
                    println!(
                        "{} mode={} rect={:?} normal={:?} work={:?} awareness={} dpi={}",
                        APPS[k].0,
                        state.mode,
                        state.rect,
                        state.normal,
                        [r.left, r.top, r.right, r.bottom],
                        GetAwarenessFromDpiAwarenessContext(ctx),
                        GetDpiForWindow(c.h)
                    );
                }
            }
            let elevated = found
                .iter()
                .filter(|c| elevation::requires_admin(c))
                .count();
            println!(
                "{} installed_without_process={} eligible={} elevated={}",
                APPS[k].0,
                launch::installed(k).is_some(),
                found.len(),
                elevated
            );
        }
    }
}

#[test]
#[ignore = "native move and resize timing, works exclusively on owned windows"]
fn motion() {
    unsafe {
        init();
        let header = std::env::var("STRATA_SUSTAINED").as_deref() == Ok("wecom");
        let _com = notify::Apartment::enter();
        let mut app = make_host(true);
        let mut owned = Vec::new();
        app.cfg["badge"] = json!(false);
        let h = app.h;
        let base = rect_of(h);
        let (w, hgt) = (base[2] - base[0], base[3] - base[1]);
        let d = app.dpi();
        let count = 80usize;
        println!("motion synthetic dimensions={w}x{hgt} dpi={d} samples={count}");
        for mode in ["empty", "selected", "compact"] {
            if mode == "selected" {
                for (i, k) in [0, 4, 3].into_iter().enumerate() {
                    let (proc, mut c) = tests::spawn(201 + i);
                    assert_eq!(pid(c.h), proc.0.id());
                    c.kind = k;
                    if header && k == 4 {
                        mounted_checks::work_header::configure_fixture(c.h);
                    }
                    app.choose(c);
                    assert_eq!(app.items.len(), i + 1);
                    owned.push(proc);
                }
                app.selected = 1;
            }
            app.cfg["compact"] = json!(mode == "compact");
            app.layout(false);
            settle(&mut app, 140);
            app.paint();
            if mode == "selected" && std::env::var_os("STRATA_SUSTAINED").is_some() {
                if header {
                    mounted_checks::work_header::verify_offscreen(&mut app, "before");
                }
                let (after, ok) = sustained(app, "fixture");
                app = after;
                assert!(ok);
                if header {
                    mounted_checks::work_header::verify_offscreen(&mut app, "after");
                }
            }
            for moving in [true, false] {
                let mut layout = vec![];
                let mut repaint = vec![];
                let mut whole = vec![];
                app = desktop::during(app, || {
                    SendMessageW(h, WM_ENTERSIZEMOVE, 0, 0);
                    for n in 0..count {
                        let step = (n % 40) as i32;
                        let delta = step.min(40 - step) * d / 32;
                        let (x, y, w2, h2) = if moving {
                            (base[0] + delta, base[1] + delta / 2, w, hgt)
                        } else {
                            (base[0], base[1], w - delta, hgt - delta)
                        };
                        let t = Instant::now();
                        assert_ne!(
                            SetWindowPos(
                                h,
                                null_mut(),
                                x,
                                y,
                                w2,
                                h2,
                                SWP_NOACTIVATE | SWP_NOZORDER
                            ),
                            0
                        );
                        let t0 = t.elapsed().as_micros();
                        if !moving {
                            InvalidateRect(h, null(), 0);
                        }
                        UpdateWindow(h);
                        GdiFlush();
                        let t1 = t.elapsed().as_micros();
                        layout.push(t0);
                        repaint.push(t1 - t0);
                        whole.push(t1);
                    }
                    SetWindowPos(
                        h,
                        null_mut(),
                        base[0],
                        base[1],
                        w,
                        hgt,
                        SWP_NOACTIVATE | SWP_NOZORDER,
                    );
                    SendMessageW(h, WM_EXITSIZEMOVE, 0, 0);
                });
                app.layout(false);
                settle(&mut app, 150);
                let name = if moving { "move" } else { "size" };
                for (stage, mut times) in [("native", layout), ("draw", repaint), ("total", whole)]
                {
                    times.sort_unstable();
                    println!("motion case={mode} operation={name} stage={stage} median_us={} p95_us={} max_us={} over16={} over50={}",times[count/2-1],times[count*95/100-1],times[count-1],times.iter().filter(|&&x|x>16667).count(),times.iter().filter(|&&x|x>50000).count());
                }
                assert_eq!(rect_of(h), base);
                if let Some(v) = app.items.get(app.selected) {
                    assert_eq!(GetParent(v.c.h), v.frame);
                    assert_eq!(rect_of(v.c.h), rect_of(v.frame));
                }
            }
        }
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(h);
        DestroyIcon(app.icon);
    }
}

#[test]
#[ignore = "measure a real attached client's resize and restore, no input"]
fn client_motion() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let available = scan(false);
        let mut before = vec![];
        for k in requested() {
            let c = available
                .iter()
                .find(|v| v.kind == k)
                .expect("independent client needed");
            assert!(c.valid() && !elevation::requires_admin(c) && IsHungAppWindow(c.h) == 0);
            before.push((c.clone(), State::get(c).unwrap()));
        }
        let mut app = test_host();
        let h = app.h;
        let base = rect_of(h);
        let w = base[2] - base[0];
        let height = base[3] - base[1];
        let mut ok = true;
        for (c, _) in &before {
            app.choose(c.clone());
            app.layout(false);
            settle(&mut app, 320);
        }
        ok &= app.items.len() == before.len();
        for index in 0..app.items.len() {
            app.action(Action::Select(index));
            settle(&mut app, 420);
            app.paint();
            let title = app.items[index].c.platform().to_owned();
            let mut region: RECT = zeroed();
            ok &= GetWindowRect(h, &mut region) != 0;
            let d = app.dpi();
            let hit = |x: i32, y: i32| {
                SendMessageW(
                    h,
                    WM_NCHITTEST,
                    0,
                    ((region.top + y * d / 96) as u16 as isize) << 16
                        | (region.left + x * d / 96) as u16 as isize,
                )
            };
            let child_mask = CreateRectRgn(0, 0, 0, 0);
            let client_frame = app.items[index].frame;
            let mut dimensions: RECT = zeroed();
            GetClientRect(client_frame, &mut dimensions);
            let grip_ok = !child_mask.is_null()
                && GetWindowRgn(client_frame, child_mask) > 1
                && PtInRegion(child_mask, dimensions.right - 2, dimensions.bottom / 2) == 0
                && PtInRegion(child_mask, dimensions.right / 2, dimensions.bottom - 2) == 0
                && PtInRegion(child_mask, dimensions.right / 2, 1) == 0
                && PtInRegion(child_mask, dimensions.right / 2, dimensions.bottom / 2) != 0
                && hit(w * 96 / d - 1, height * 48 / d) == HTRIGHT as isize
                && hit(w * 48 / d, height * 96 / d - 1) == HTBOTTOM as isize
                && hit(w * 96 / d - 8, height * 96 / d - 8) == HTBOTTOMRIGHT as isize;
            DeleteObject(child_mask);
            println!("real client={title} right_bottom_grip={grip_ok}");
            ok &= grip_ok;
            let hit_ok = hit(46, 42) == HTCAPTION as isize
                && hit(174, 44) == HTCLIENT as isize
                && hit(38, 95) == HTCLIENT as isize
                && hit(app.side() + 30, 15)
                    == if app.caption_profile().fused() {
                        HTCLIENT as isize
                    } else {
                        HTCAPTION as isize
                    };
            ok &= hit_ok;
            if std::env::var_os("STRATA_SUSTAINED").is_some() {
                println!("real client={title} header_hit={hit_ok}");
                let (next, stable) = sustained(app, &title);
                app = next;
                ok &= stable;
                continue;
            }
            let from = POINT {
                x: region.left + 90,
                y: region.top + 80,
            };
            let mut travel = caption::Travel::new(region, from, 4);
            let mut caption_times = Vec::new();
            let mut precise = true;
            for n in 1..=60 {
                let dx = 12 * n.min(60 - n);
                let dy = 3 * n.min(60 - n);
                let start = Instant::now();
                ok &= travel.apply(
                    h,
                    POINT {
                        x: from.x + dx,
                        y: from.y + dy,
                    },
                );
                GdiFlush();
                let cost = start.elapsed();
                caption_times.push(cost.as_micros());
                precise &= rect_of(h) == [base[0] + dx, base[1] + dy, base[2] + dx, base[3] + dy];
                if let Some(rest) = Duration::from_millis(12).checked_sub(cost) {
                    std::thread::sleep(rest);
                }
            }
            caption_times.sort_unstable();
            println!("real client={title} op=caption n=60 median_us={} p95_us={} max_us={} over50={} exact={precise} header_hit={hit_ok}",caption_times[29],caption_times[56],caption_times[59],caption_times.iter().filter(|&&x|x>50000).count());
            ok &= precise;
            for (moving, force_children) in [(true, false), (false, false), (false, true)] {
                let mut frames = vec![];
                let mut resize_cost = vec![];
                let mut repaint_cost = vec![];
                let count = 40;
                app = desktop::during(app, || {
                    SendMessageW(h, WM_ENTERSIZEMOVE, 0, 0);
                    for i in 0..count {
                        let shift = 3 * (i + 1).min(count - i - 1);
                        let (x, y, sw, sh) = if moving {
                            (base[0] + shift, base[1] + shift / 2, w, height)
                        } else {
                            (base[0], base[1], w - shift, height - shift)
                        };
                        let start = Instant::now();
                        ok &= SetWindowPos(
                            h,
                            null_mut(),
                            x,
                            y,
                            sw,
                            sh,
                            SWP_NOACTIVATE | SWP_NOZORDER,
                        ) != 0;
                        let resize_time = start.elapsed();
                        if force_children {
                            // Retain the original extra forced update as a
                            // separate stress case for the whole child tree.
                            InvalidateRect(h, null(), 0);
                            UpdateWindow(h);
                        } else if moving {
                            UpdateWindow(h);
                        }
                        GdiFlush();
                        let cost = start.elapsed();
                        resize_cost.push(resize_time.as_micros());
                        repaint_cost.push((cost - resize_time).as_micros());
                        frames.push(cost.as_micros());
                        if let Some(rest) = Duration::from_millis(16).checked_sub(cost) {
                            std::thread::sleep(rest);
                        }
                    }
                    SendMessageW(h, WM_EXITSIZEMOVE, 0, 0);
                });
                app.sync_extra();
                app.layout(false);
                app.poll_clients();
                settle(&mut app, 260);
                let v = &app.items[index];
                let fit = rect_of(v.c.h) == rect_of(v.frame) && rect_of(h) == base;
                let region = CreateRectRgn(0, 0, 0, 0);
                let rounded = GetWindowRgn(h, region) > 1
                    && PtInRegion(region, 0, 0) == 0
                    && PtInRegion(region, w / 2, height / 2) != 0;
                DeleteObject(region);
                frames.sort_unstable();
                resize_cost.sort_unstable();
                repaint_cost.sort_unstable();
                let op = if moving {
                    "move"
                } else if force_children {
                    "size_forced"
                } else {
                    "size"
                };
                println!("real client={title} op={op} n={count} median_us={} p95_us={} max_us={} over50={} fit={fit} rounded={rounded}",frames[19],frames[37],frames[39],frames.iter().filter(|&&t|t>50000).count());
                if !moving {
                    println!("real client={title} resize_pos_median_us={} p95_us={} paint_median_us={} p95_us={}",resize_cost[19],resize_cost[37],repaint_cost[19],repaint_cost[37]);
                }
                ok &= fit && rounded && IsHungAppWindow(v.c.h) == 0;
            }
            // End at a *different* size after an intermediate pause. A
            // same-size roundtrip cannot detect a missing final resize.
            let frame = app.items[index].frame;
            let child = app.items[index].c.h;
            let inside = |x: i32, y: i32| {
                let f = rect_of(frame);
                rect_of(child) == f && f[2] == base[0] + x && f[3] == base[1] + y
            };
            let resize = |width, height| {
                SetWindowPos(
                    h,
                    null_mut(),
                    base[0],
                    base[1],
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                ) != 0
            };
            let mut pause = false;
            let mut total = 0;
            app = desktop::during(app, || {
                SendMessageW(h, WM_ENTERSIZEMOVE, 0, 0);
                ok &= resize(w - 52, height - 28);
                let start = Instant::now();
                let mut message: MSG = zeroed();
                while start.elapsed() < Duration::from_millis(950) {
                    if PeekMessageW(&mut message, h, WM_TIMER, WM_TIMER, PM_REMOVE) != 0 {
                        DispatchMessageW(&message);
                    }
                    if inside(w - 52, height - 28) {
                        pause = true;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(4));
                }
                total = start.elapsed().as_millis();
                ok &= resize(w - 16, height - 8);
                SendMessageW(h, WM_EXITSIZEMOVE, 0, 0);
            });
            let end = Instant::now();
            app.sync_extra();
            app.layout(false);
            let end_ms = end.elapsed().as_millis();
            settle(&mut app, 260);
            let final_fit = inside(w - 16, height - 8);
            ok &= resize(w, height);
            app.layout(false);
            settle(&mut app, 190);
            let base_fit = inside(w, height) && rect_of(h) == base;
            println!("real client={title} paused_fit={pause} pause_ms={total} release_fit={final_fit} release_layout_ms={end_ms} original_fit={base_fit}");
            ok &= pause && final_fit && base_fit;
        }
        while !app.restore_all() {
            settle(&mut app, 300);
        }
        settle(&mut app, 440);
        app.cleanup();
        DestroyWindow(h);
        DestroyIcon(app.icon);
        for (c, state) in &before {
            ok &= State::get(c).is_some_and(|after| state.compare(&after, c.kind));
        }
        assert!(ok);
    }
}

#[test]
#[ignore = "interactive keyboard focus on two synthetic test windows only"]
fn edit_focus() {
    editor_case(false);
}

#[test]
#[ignore = "controlled EDIT, direct WM_CHAR only, no IME in this fixture"]
fn edit_focus_direct() {
    editor_case(true);
}

// Comparison for edit_focus. The two runs use the same native test EDIT.
// One leaves the fixture independent. The other uses only a stock STATIC
// window and SetParent, without Strata UI, hooks, activation, or IME changes.
#[test]
#[ignore = "type one key in the isolated, standalone Windows test EDIT"]
fn edit_unhosted() {
    edit_reference(false);
}

#[test]
#[ignore = "type one key in a Windows test EDIT parented by a stock STATIC"]
fn edit_basic() {
    edit_reference(true);
}

fn edit_reference(basic: bool) {
    unsafe {
        init();
        let (owner, fixture) = tests::spawn(212);
        let edit = GetDlgItem(fixture.h, 16);
        let tid = GetWindowThreadProcessId(edit, null_mut());
        assert!(tid != 0 && pid(edit) == owner.0.id());
        let normal = GetWindowLongW(fixture.h, GWL_STYLE);
        let top = if basic {
            let top = CreateWindowExW(
                WS_EX_APPWINDOW,
                w("STATIC").as_ptr(),
                w("Strata · 本机兼容性测试").as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_VISIBLE,
                125,
                125,
                1220,
                980,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!top.is_null());
            ShowWindow(fixture.h, SW_HIDE);
            SetWindowLongW(
                fixture.h,
                GWL_STYLE,
                (WS_CHILD | WS_TABSTOP | WS_CLIPSIBLINGS) as _,
            );
            SetParent(fixture.h, top);
            assert_ne!(
                SetWindowPos(
                    fixture.h,
                    null_mut(),
                    12,
                    12,
                    1024,
                    740,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW
                ),
                0
            );
            top
        } else {
            fixture.h
        };
        let start = Instant::now();
        let mut entered = None::<Instant>;
        let mut focus_samples = 0;
        let mut caret_samples = 0;
        let mut length = 0;
        while start.elapsed() < Duration::from_secs(22) {
            if basic {
                let mut m = zeroed();
                for _ in 0..32 {
                    if PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) == 0 {
                        break;
                    }
                    TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            assert!(
                pid(edit) == owner.0.id()
                    && GetParent(edit) == fixture.h
                    && GetAncestor(edit, GA_ROOT) == top
            );
            let mut info: GUITHREADINFO = zeroed();
            info.cbSize = size_of::<GUITHREADINFO>() as _;
            if GetGUIThreadInfo(tid, &mut info) != 0
                && info.hwndFocus == edit
                && GetForegroundWindow() == top
            {
                focus_samples += 1;
                if info.hwndCaret == edit {
                    caret_samples += 1;
                }
                length = SendMessageW(edit, WM_GETTEXTLENGTH, 0, 0);
                if length > 0
                    && entered.get_or_insert_with(Instant::now).elapsed()
                        >= Duration::from_millis(1800)
                {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(16));
        }
        if basic {
            SetParent(fixture.h, null_mut());
            SetWindowLongW(fixture.h, GWL_STYLE, normal);
            DestroyWindow(top);
        }
        println!("bare_parent={basic} strata_host=false focus_samples={focus_samples} caret_samples={caret_samples} input_length={length}");
        assert!(focus_samples > 20 && length == 1);
    }
}

fn editor_case(direct: bool) {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        // This interactive test needs an ordinary foreground-capable
        // window. Keep off-screen benchmarks out of the task switcher.
        let mut app = make_host_with_style(false, WS_EX_APPWINDOW);
        app.cfg["badge"] = json!(false);
        SetTimer(app.h, 2, 100, None);
        let initial_foreground = GetForegroundWindow() == app.h;
        let (owner, mut first) = tests::spawn(if direct { 211 } else { 208 });
        let keyboard = !direct && std::env::var_os("STRATA_TEST_REAL_EDIT").is_some();
        println!("editor fixture direct={direct} manual_key={keyboard}");
        let (other, mut second) = tests::spawn(209);
        let edit = GetDlgItem(first.h, 16);
        assert!(!edit.is_null() && pid(edit) == owner.0.id());
        first.kind = 4;
        second.kind = 0;
        println!(
            "initial_foreground={initial_foreground} after_fixtures={}",
            GetForegroundWindow() == app.h
        );
        app.choose(first.clone());
        let mut next = Some(second);
        app.layout(false);
        app.action(Action::Select(0));
        app = mounted_checks::pump(app, 700, false);
        assert_ne!(app.h as usize, 0);
        let mut passed = true;
        if GetForegroundWindow() != app.h {
            app.show();
            let wait = Instant::now();
            let seconds = std::env::var("STRATA_TEST_FOCUS_TIMEOUT")
                .ok()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(9)
                .clamp(9, 90);
            while GetForegroundWindow() != app.h && wait.elapsed() < Duration::from_secs(seconds) {
                app = mounted_checks::pump(app, 80, false);
            }
        }
        if GetForegroundWindow() == app.h {
            app.action(Action::Select(0));
            app = mounted_checks::pump(app, 270, false);
            assert_eq!(pid(first.h), owner.0.id());
            if !keyboard {
                assert_ne!(PostMessageW(first.h, tests::FOCUS_EDITOR, 0, 0), 0);
            } else {
                let wait = Instant::now();
                while GetFocus() != edit && wait.elapsed() < Duration::from_secs(58) {
                    app = mounted_checks::pump(app, 80, false);
                }
                let timeout = Instant::now();
                while GetFocus() == edit
                    && timeout.elapsed() < Duration::from_secs(9)
                    && SendMessageW(edit, WM_GETTEXTLENGTH, 0, 0) == 0
                {
                    app = mounted_checks::pump(app, 45, false);
                }
                println!(
                    "manual editor focus={} characters={}",
                    GetFocus() == edit,
                    SendMessageW(edit, WM_GETTEXTLENGTH, 0, 0)
                );
            }
            for (index, (step, ch)) in [
                ("initial", '窗'),
                ("switch", '口'),
                ("restore", 'A'),
                ("host_focus", '测'),
            ]
            .into_iter()
            .enumerate()
            {
                if index == 1 {
                    app.items[0].remember_focus();
                    app.choose(next.take().unwrap());
                    SetFocus(app.h);
                    app.action(Action::Select(1));
                    app = mounted_checks::pump(app, 190, false);
                    app.action(Action::Select(0));
                } else if index == 2 {
                    ShowWindow(app.h, SW_MINIMIZE);
                    app.layout(false);
                    app = mounted_checks::pump(app, 160, false);
                    app.show();
                    app.layout(true);
                } else if index == 3 {
                    // The editor was already selected. A late focus transfer
                    // to our own host must not strand input there.
                    app.items[0].remember_focus();
                    SetFocus(app.h);
                }
                let start = Instant::now();
                loop {
                    app = mounted_checks::pump(app, 50, false);
                    let mut current: GUITHREADINFO = zeroed();
                    current.cbSize = size_of::<GUITHREADINFO>() as _;
                    if GetGUIThreadInfo(GetWindowThreadProcessId(edit, null_mut()), &mut current)
                        != 0
                        && current.hwndCaret == edit
                        && current.hwndFocus == edit
                        || start.elapsed() >= Duration::from_millis(1550)
                    {
                        break;
                    }
                }
                println!("caret_wait_ms={}", start.elapsed().as_millis());
                let mut info: GUITHREADINFO = zeroed();
                info.cbSize = size_of::<GUITHREADINFO>() as _;
                let caret = GetGUIThreadInfo(GetWindowThreadProcessId(edit, null_mut()), &mut info)
                    != 0
                    && info.hwndCaret == edit;
                let focused = GetFocus() == edit && info.hwndFocus == edit;
                let id_of = |w: HWND| {
                    if w.is_null() {
                        "none"
                    } else if w == edit {
                        "editor"
                    } else if w == first.h {
                        "client"
                    } else if w == app.h {
                        "host"
                    } else {
                        "other"
                    }
                };
                println!(
                    "active={} api_focus={} local_focus={} caret={} foreground={}",
                    id_of(info.hwndActive),
                    id_of(info.hwndFocus),
                    id_of(GetFocus()),
                    id_of(info.hwndCaret),
                    id_of(GetForegroundWindow())
                );
                let mut rect: RECT = zeroed();
                GetWindowRect(edit, &mut rect);
                let hit = WindowFromPoint(POINT {
                    x: rect.left + 25,
                    y: rect.top + 20,
                }) == edit;
                if focused && pid(edit) == owner.0.id() && !(keyboard && index == 0) {
                    // Only the synthetic process is eligible to receive the test characters.
                    SendMessageW(edit, WM_CHAR, ch as usize, 1);
                }
                let count = SendMessageW(edit, WM_GETTEXTLENGTH, 0, 0) as usize;
                app = mounted_checks::pump(app, 110, false);
                let still_focused =
                    GetGUIThreadInfo(GetWindowThreadProcessId(edit, null_mut()), &mut info) != 0
                        && info.hwndFocus == edit;
                println!(
                    "after typing focused={} caret={}",
                    still_focused,
                    info.hwndCaret == edit
                );
                println!("synthetic editor {step} focus={focused} caret={caret} hit={hit} length={count}");
                passed &= focused
                    && caret
                    && hit
                    && count == index + 1
                    && still_focused
                    && info.hwndCaret == edit;
            }
        } else {
            let fg = GetForegroundWindow();
            println!(
                "test window was in the background; our fixture foreground={}",
                pid(fg) == owner.0.id() || pid(fg) == other.0.id()
            );
            passed = false;
        }
        let restored = app.restore_all();
        app = mounted_checks::pump(app, 160, false);
        let independent = GetParent(first.h).is_null() && GetParent(edit) == first.h;
        app.cleanup();
        DestroyWindow(app.h);
        DestroyIcon(app.icon);
        assert!(passed && restored && independent);
    }
}

#[test]
#[ignore = "manual input check, attach selected apps temporarily without generating input"]
fn interactive() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let desired = requested();
        let mut app = test_host();
        app.cfg["hide"] = json!(false);
        // Use the same taskbar presence as a production instance for the
        // manual focus and hit test, unlike unattended test tool windows.
        ShowWindow(app.h, SW_HIDE);
        SetWindowLongW(
            app.h,
            GWL_EXSTYLE,
            GetWindowLongW(app.h, GWL_EXSTYLE) & !(WS_EX_TOOLWINDOW as i32),
        );
        app.show();
        app.path = std::env::temp_dir().join(format!(
            "strata-workspace-test-{}.json",
            GetCurrentProcessId()
        ));
        app.reload();
        app.list.retain(|c| desired.contains(&c.kind));
        if app.list.is_empty() {
            panic!("No independent client window");
        }
        app.bulk();
        app.selected = app.items.iter().position(|v| v.c.kind == 4).unwrap_or(0);
        app.show();
        app.layout(true);
        let h = app.h;
        println!("interactive work area ready clients={}", app.items.len());
        SetTimer(h, 1, 1800, None);
        SetTimer(h, 2, 100, None);
        app.arm_badges();
        let started = Instant::now();
        let mut app = dispatch_messages(app, |_| started.elapsed() < Duration::from_secs(150));
        while !app.restore_all() {
            settle(&mut app, 500);
        }
        app.cleanup();
        if IsWindow(h) != 0 {
            DestroyWindow(h);
        }
        DestroyIcon(app.icon);
        let _ = fs::remove_file(&app.path);
        println!("input session finished, clients released");
    }
}

#[test]
#[ignore = "read-only window relationships, no window text"]
fn topology() {
    unsafe extern "system" fn child(h: HWND, arg: LPARAM) -> BOOL {
        let id = arg as u32;
        if pid(h) != id {
            return 1;
        }
        let class = detect::class(h);
        let size = detect::normal_size(h);
        if class.to_lowercase().contains("ding") || size.0 >= 490 && size.1 >= 300 {
            let par = GetParent(h);
            let own = GetWindow(h, GW_OWNER);
            let root = GetAncestor(h, GA_ROOT);
            println!("ding class={class} parent={} owner={} root={} root_local={} child={} visible={} enabled={} size={size:?} hung={} rect={:?}",detect::class(par),detect::class(own),detect::class(root),pid(root)==id, GetWindowLongW(h,GWL_STYLE) as u32 & WS_CHILD!=0,IsWindowVisible(h)!=0,IsWindowEnabled(h)!=0,IsHungAppWindow(h)!=0,rect_of(h));
        }
        1
    }
    unsafe extern "system" fn top(h: HWND, arg: LPARAM) -> BOOL {
        if matches!(
            detect::class(h).as_str(),
            CLASS | "FocusWindow.Rust.Host.01"
        ) {
            let mut info = (pid(h), Vec::<(usize, HWND)>::new());
            EnumWindows(Some(collect_hosted), &mut info as *mut _ as _);
            println!(
                "{} count={} visible={} iconic={} rect={:?}",
                detect::class(h),
                info.1.len(),
                IsWindowVisible(h) != 0,
                IsIconic(h) != 0,
                rect_of(h)
            );
            for (k, wnd) in info.1 {
                let mut ui: GUITHREADINFO = zeroed();
                ui.cbSize = size_of::<GUITHREADINFO>() as _;
                let valid =
                    GetGUIThreadInfo(GetWindowThreadProcessId(wnd, null_mut()), &mut ui) != 0;
                println!("managed {} class={} active={} focus_known={} focus_in_client={} focus_class={} enabled={} client_style={:x} ex={:x}",APPS[k].0,detect::class(wnd), GetAncestor(wnd,GA_ROOT)==h,valid, ui.hwndFocus==wnd||IsChild(wnd,ui.hwndFocus)!=0,detect::class(ui.hwndFocus),IsWindowEnabled(wnd)!=0,GetWindowLongW(wnd,GWL_STYLE),GetWindowLongW(wnd,GWL_EXSTYLE));
            }
        }
        if arg != 0 {
            child(h, arg);
            EnumChildWindows(h, Some(child), arg);
        }
        1
    }
    unsafe {
        init();
        let h = FindWindowW(w("CTrayUIMgr_ClassName").as_ptr(), null());
        let id = if !h.is_null() && client_kind(h) == Some(3) {
            pid(h)
        } else {
            0
        };
        EnumWindows(Some(top), id as _);
    }
}

#[test]
#[ignore = "read-only, no client configuration or chat data"]
fn tray_survey() {
    unsafe extern "system" fn owner(h: HWND, data: LPARAM) -> BOOL {
        let (id, stats) = &mut *(data as *mut (u32, [usize; 3]));
        if pid(h) == *id && detect::class(h).ends_with("TrayIconMessageWindowClass") {
            let addr = shell_icons::Address::Window(h as usize, 0);
            let mut rect = zeroed();
            let result = Shell_NotifyIconGetRect(&addr.icon(), &mut rect);
            stats[0] += 1;
            stats[1] += usize::from(result >= 0);
            stats[2] += usize::from(addr.present());
        }
        1
    }
    unsafe extern "system" fn inspect_tray(h: HWND, _: LPARAM) -> BOOL {
        if client_kind(h) == Some(4)
            && matches!(detect::class(h).as_str(), "PerryShadowWnd" | "WeWorkWindow")
        {
            println!(
                "wecom registered_visible={} found={}",
                shell_icons::registered(pid(h)).len(),
                shell_icons::locate(pid(h), 4, true).is_some()
            );
        }
        if let Some(k) = client_kind(h) {
            let c = detect::class(h);
            for uid in [0, 1, 2, 3, 4, 1000] {
                let mut id: NOTIFYICONIDENTIFIER = zeroed();
                id.cbSize = size_of::<NOTIFYICONIDENTIFIER>() as _;
                id.hWnd = h;
                id.uID = uid;
                let mut r = zeroed();
                let hr = Shell_NotifyIconGetRect(&id, &mut r);
                if hr >= 0 {
                    println!(
                        "tray {} class={} id={} availability={} size={}x{}",
                        APPS[k].0,
                        c,
                        uid,
                        hr,
                        r.right - r.left,
                        r.bottom - r.top
                    );
                }
            }
            if k == 3
                && (c.contains("Ding") || c.contains("Tray") || c.contains("Frame") || c.is_empty())
            {
                println!(
                    "tray candidate native={} owner={} size={:?} valid={} enabled={} hidden={}",
                    c,
                    !GetWindow(h, GW_OWNER).is_null(),
                    detect::normal_size(h),
                    IsWindow(h) != 0,
                    IsWindowEnabled(h) != 0,
                    IsWindowVisible(h) == 0
                );
            }
        }
        1
    }
    unsafe {
        init();
        EnumWindows(Some(inspect_tray), 0);
        let main = FindWindowW(w(CLASS).as_ptr(), null());
        if !main.is_null() {
            let mut hosted = (pid(main), Vec::<(usize, HWND)>::new());
            EnumWindows(Some(collect_hosted), &mut hosted as *mut _ as _);
            let wx: Vec<_> = hosted
                .1
                .iter()
                .filter(|(kind, _)| *kind == 0)
                .map(|(_, h)| pid(*h))
                .collect();
            let owner_id = shell_icons::wechat_guid_owner(&wx);
            let mut area = zeroed();
            let status = Shell_NotifyIconGetRect(
                &shell_icons::Address::Window(main as usize, 1).icon(),
                &mut area,
            );
            println!(
                "manager icon status={status} box={}x{} wechat_count={} guid_resolved={}",
                area.right - area.left,
                area.bottom - area.top,
                wx.len(),
                owner_id.is_some()
            );
            for (k, wnd) in hosted.1 {
                if k != 0 {
                    continue;
                }
                let mut report = (pid(wnd), [0usize; 3]);
                EnumWindows(Some(owner), &mut report as *mut _ as _);
                println!("hosted WeChat tray_windows={} local_uid={} visible_uid={} image_visible_guid={} guid_owner={}",report.1[0],report.1[1],report.1[2],shell_icons::registered(report.0).len(),Some(report.0)==owner_id);
            }
        }
    }
}

use std::time::{Duration, Instant};
mod frame_checks;

#[derive(Debug, PartialEq, Eq)]
struct State {
    style: u32,
    ex: u32,
    mode: u32,
    normal: [i32; 4],
    rect: [i32; 4],
    visible: bool,
    owner: usize,
    parent: usize,
}
unsafe fn rect_of(h: HWND) -> [i32; 4] {
    let mut r = zeroed();
    GetWindowRect(h, &mut r);
    [r.left, r.top, r.right, r.bottom]
}
impl State {
    unsafe fn get(c: &Candidate) -> Option<Self> {
        let h = c.h;
        let mut wp: WINDOWPLACEMENT = zeroed();
        wp.length = size_of::<WINDOWPLACEMENT>() as _;
        if !c.valid()
            || detect::process_time(c.pid) != Some(c.start)
            || GetWindowPlacement(h, &mut wp) == 0
        {
            return None;
        }
        let r = wp.rcNormalPosition;
        Some(Self {
            style: GetWindowLongW(h, GWL_STYLE) as u32,
            ex: GetWindowLongW(h, GWL_EXSTYLE) as u32,
            mode: wp.showCmd,
            normal: [r.left, r.top, r.right, r.bottom],
            rect: rect_of(h),
            visible: IsWindowVisible(h) != 0,
            owner: GetWindow(h, GW_OWNER) as _,
            parent: GetParent(h) as _,
        })
    }
    fn compare(&self, other: &Self, kind: usize) -> bool {
        let delta = |a: [i32; 4], b: [i32; 4]| std::array::from_fn::<_, 4, _>(|i| b[i] - a[i]);
        println!("restore {} visible={} standalone={} style_xor={:x} ex_xor={:x} mode={}->{} normal_delta={:?} rect_delta={:?} exact={}",
            APPS[kind].0,other.visible,other.parent==0&&other.owner==0,self.style^other.style,
            self.ex^other.ex,self.mode,other.mode,delta(self.normal,other.normal),delta(self.rect,other.rect),self==other);
        self == other
    }
}

unsafe fn test_host() -> Box<App> {
    make_host(false)
}
unsafe fn make_host(bench: bool) -> Box<App> {
    make_host_with_style(bench, WS_EX_TOOLWINDOW)
}
unsafe fn make_host_with_style(bench: bool, exstyle: u32) -> Box<App> {
    // The latency harness also puts the selected client outside the virtual
    // screen. Give that host the same redirection as a parked account.
    let exstyle = if bench {
        exstyle | WS_EX_LAYERED | WS_EX_TRANSPARENT
    } else {
        exstyle
    };
    let module = GetModuleHandleW(null());
    let icon = ui::icon();
    static CASE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CASE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let cls = w(&format!("Strata.LocalTest.{}.{n}", GetCurrentProcessId()));
    let wc = WNDCLASSW {
        style: CS_DBLCLKS,
        lpfnWndProc: Some(proc),
        hInstance: module,
        hIcon: icon,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: cls.as_ptr(),
        ..zeroed()
    };
    assert_ne!(RegisterClassW(&wc), 0);
    let mut area = zeroed();
    assert_ne!(
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut area as *mut RECT as _, 0),
        0
    );
    let cfg = json!({"updates":false,"guard":false,"badge":true,"theme":1,"notes":{}});
    let b = placement::Bounds::from_cfg(&cfg, area, GetDpiForSystem() as i32);
    let h = CreateWindowExW(
        exstyle,
        cls.as_ptr(),
        w("Strata · 本机兼容性测试").as_ptr(),
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        if bench && std::env::var_os("STRATA_BENCH_PRIMARY").is_none() {
            GetSystemMetrics(SM_XVIRTUALSCREEN) - b.width - 640
        } else {
            b.x
        },
        b.y,
        b.width,
        b.height,
        null_mut(),
        null_mut(),
        module,
        null(),
    );
    assert!(!h.is_null());
    windows_sys::Win32::UI::Input::Ime::ImmAssociateContext(h, null_mut());
    let mut app = Box::new(App::new(h, icon, cfg, PathBuf::new()));
    app.sync_extra();
    if bench {
        assert_ne!(SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA), 0);
        ShowWindow(h, SW_SHOWNOACTIVATE);
    } else {
        app.show();
    }
    app
}

// Service native paint, WinEvent and observer results while a cross-process child
// updates itself. No clicks, keystrokes or navigation calls are sent to clients.
unsafe fn settle(app: &mut App, ms: u64) {
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(ms) {
        let mut m = zeroed();
        for _ in 0..64 {
            if PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) == 0 {
                break;
            }
            if m.hwnd == app.h {
                match m.message {
                    DRAW_RAIL => {
                        app.paint_badges();
                        continue;
                    }
                    DRAW => {
                        app.paint();
                        continue;
                    }
                    ALIGN_CLIENT => {
                        app.align_clients(Some((m.wParam, m.lParam as HWND)));
                        continue;
                    }
                    DIRTY_BADGE | CLIENT_NOTICE => {
                        app.badge_event(m.message, m.wParam, m.lParam as _);
                        continue;
                    }
                    COMPANION => {
                        app.badge_event(COMPANION, m.wParam, m.lParam as _);
                        for v in &mut app.items {
                            v.new_companion(m.wParam, m.lParam as _);
                        }
                        continue;
                    }
                    EVENT | BADGE | SHELL_CHANGE | TRAY_RELAY | KEY_RELAY => continue,
                    _ => {}
                }
            }
            DispatchMessageW(&m);
        }
        app.poll_clients();
        app.service_client_frame();
        if app.refresh_title() {
            app.refresh();
        }
        std::thread::sleep(Duration::from_millis(12));
    }
}

unsafe fn check_layout(app: &App, phase: &str, front: Option<usize>) -> bool {
    let mut ok = true;
    for (i, v) in app.items.iter().enumerate() {
        let h = v.c.h;
        let frame = rect_of(v.frame);
        let child = rect_of(h);
        let attached = v.c.valid()
            && GetParent(h) == v.frame
            && GetWindowLongW(h, GWL_STYLE) as u32 & WS_CHILD != 0;
        let on = GetParent(v.frame) == app.h && IsWindowVisible(h) != 0;
        let parked = v.safely_parked() && IsWindowVisible(h) != 0;
        let delta = std::array::from_fn::<_, 4, _>(|j| child[j] - frame[j]);
        let fits = delta.iter().all(|d| d.unsigned_abs() <= 2);
        let mut info: GUITHREADINFO = zeroed();
        info.cbSize = size_of::<GUITHREADINFO>() as _;
        let focus = GetGUIThreadInfo(GetWindowThreadProcessId(h, null_mut()), &mut info) != 0
            && (info.hwndFocus == h || IsChild(h, info.hwndFocus) != 0);
        let visible = front == Some(i);
        let valid = attached
            && fits
            && IsHungAppWindow(h) == 0
            && if visible {
                on && app.selected == i
            } else {
                parked
            };
        let sample = v.watch.samples.last().copied();
        println!("{phase} {} attached={attached} active={on} parked={parked} fit_delta={delta:?} focus={focus} foreground={} samples={} last={sample:?} shown={} dot={} nav={:?} valid={valid}",
            APPS[v.c.kind].0, GetForegroundWindow()==app.h, v.watch.samples.len(),v.unread,v.watch.unknown,v.watch.observed_navigation());
        ok &= valid;
    }
    ok
}

fn requested() -> Vec<usize> {
    let arg = std::env::var("FW_LIVE_CLIENTS").expect("explicit FW_LIVE_CLIENTS required");
    let mut targets = vec![];
    for name in arg.split(',') {
        let kind = match name {
            "weixin" => 0,
            "ding" => 3,
            "wecom" => 4,
            _ => panic!("choose weixin,ding,wecom"),
        };
        assert!(!targets.contains(&kind));
        targets.push(kind);
    }
    targets
}

#[test]
#[ignore = "interactive integration test on explicitly selected standalone clients"]
fn roundtrip() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        run_cycle(standalone_clients(), false);
    }
}

unsafe fn standalone_clients() -> Vec<(Candidate, State)> {
    let windows = scan(false);
    let mut before = vec![];
    for k in requested() {
        let v: Vec<_> = windows.iter().filter(|c| c.kind == k).collect();
        assert!(
            !v.is_empty() && (k == 0 || v.len() == 1),
            "{} requires visible independent main windows",
            APPS[k].0
        );
        for c in v {
            assert!(!elevation::requires_admin(c) && IsHungAppWindow(c.h) == 0);
            let state = State::get(c).unwrap();
            assert!(state.visible && state.parent == 0 && state.owner == 0);
            println!(
                "before {} dpi={} size={:?} mode={}",
                c.platform(),
                GetDpiForWindow(c.h),
                detect::normal_size(c.h),
                state.mode
            );
            before.push((c.clone(), state));
        }
    }
    before
}

#[test]
fn validate_harness_on_three_owned_windows() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let mut owned = vec![];
        let mut before = vec![];
        for (i, kind) in [0, 3, 4].into_iter().enumerate() {
            let (child, mut c) = tests::spawn(i + 123);
            c.kind = kind;
            owned.push(child);
            let state = State::get(&c).unwrap();
            before.push((c, state));
        }
        println!("Synthetic windows only; no installed client will be attached.");
        run_cycle(before, true);
    }
}

unsafe fn run_cycle(before: Vec<(Candidate, State)>, synthetic: bool) {
    let mut app = test_host();
    let mut valid = true;
    let mut icons = Vec::new();
    if !synthetic {
        for (c, _) in &before {
            let address = shell_icons::locate(
                c.pid,
                c.kind,
                before
                    .iter()
                    .filter(|(other, _)| other.kind == c.kind)
                    .count()
                    == 1,
            );
            println!(
                "tray before {} address={}",
                c.platform(),
                match address {
                    Some(shell_icons::Address::Window(_, _)) => "window",
                    Some(shell_icons::Address::Guid(_)) => "guid",
                    None => "unresolved",
                }
            );
            icons.push((c, address));
        }
    }
    for (c, _) in &before {
        if synthetic {
            app.replace_list(vec![c.clone()]);
        } else {
            app.reload();
        }
        let Some(i) = app.list.iter().position(|v| v.identity() == c.identity()) else {
            valid = false;
            break;
        };
        let n = app.items.len();
        app.action(Action::Attach(i));
        if app.items.len() <= n {
            println!("attach failed {} {}", c.platform(), app.status);
            valid = false;
            break;
        }
        let selected = app.selected;
        app.items[selected].watch.check_badges_only();
        let key = app.extra.keys[selected].clone();
        app.cfg["notes"][key]["mode"] = json!(1);
        settle(&mut app, 840);
        valid &= check_layout(&app, "attach", Some(selected));
    }
    let count = app.items.len();
    if valid && count > 0 {
        if !synthetic {
            app.tray = app.notify(NIM_ADD);
            app.sync_tray_icons(true);
            settle(&mut app, 360);
            println!("tray manager={}", app.tray);
            for (c, address) in &icons {
                println!(
                    "tray attached {} masked={} visible={:?}",
                    c.platform(),
                    app.extra.icons_state.masked(c.pid),
                    address.map(|a| a.present())
                );
            }
        }
        for i in (0..count).chain((0..count.saturating_sub(1)).rev()) {
            app.action(Action::Select(i));
            for v in &mut app.items {
                v.watch.check_badges_only();
            }
            settle(&mut app, 820);
            valid &= check_layout(&app, "select", Some(i));
        }
        ShowWindow(app.h, SW_MINIMIZE);
        app.layout(false);
        for v in &mut app.items {
            v.watch.check_badges_only();
        }
        settle(&mut app, 1100);
        valid &= check_layout(&app, "minimize", None);
        app.show();
        app.layout(true);
        settle(&mut app, 520);
        valid &= check_layout(&app, "show", Some(app.selected));
        for v in &app.items {
            let good = v.watch.samples.iter().filter(|(n, _)| n.is_some()).count();
            println!(
                "observer {} usable={good}/{}",
                v.c.platform(),
                v.watch.samples.len()
            );
            valid &= good > 0;
            if synthetic {
                valid &= v.watch.samples.iter().all(|s| *s == (Some(6), false));
            }
        }
    }
    if count > 1 {
        app.action(Action::Detach(0));
        settle(&mut app, 260);
        valid &= app.items.len() + 1 == count;
        valid &= check_layout(&app, "detach", Some(app.selected));
    }
    app.action(Action::Restore);
    while !app.items.is_empty() {
        println!("Waiting for outstanding native restore");
        settle(&mut app, 500);
        app.restore_all();
    }
    settle(&mut app, 550);
    if app.tray {
        app.notify(NIM_DELETE);
    }
    app.cleanup();
    for (c, address) in &icons {
        let shown = address.map(|a| a.present());
        println!("tray restore {} visible={shown:?}", c.platform());
        valid &= shown != Some(false);
    }
    DestroyWindow(app.h);
    DestroyIcon(app.icon);
    for (c, s) in &before {
        if let Some(after) = State::get(c) {
            valid &= s.compare(&after, c.kind);
        } else {
            println!("restore {} no longer available", c.platform());
            valid = false;
        }
    }
    assert!(valid, "check the measurements above");
}

pub(super) unsafe extern "system" fn collect_hosted(h: HWND, arg: LPARAM) -> BOOL {
    let (parent, items) = &mut *(arg as *mut (u32, Vec<(usize, HWND)>));
    if pid(h) == *parent {
        if GetAncestor(h, GA_ROOT) == h {
            EnumChildWindows(h, Some(collect_hosted), arg);
        }
    } else if pid(GetParent(h)) == *parent {
        if let Some(k) = client_kind(h) {
            if IsWindowVisible(h) != 0
                && detect::primary(k, &detect::class(h), APPS[k].0, detect::normal_size(h))
            {
                items.push((k, h));
            }
        }
    }
    1
}

fn measure(p: &[u32], w: usize, h: usize, d: usize, k: usize, nav: access::Navigation) {
    if k == 3 && w * 96 / d >= 150 && h * 96 / d >= 170 {
        let at = |x: usize, y: usize| p[(y * d / 96) * w + (x * d / 96)] & 0xffffff;
        let diff = |a: u32, b: u32| {
            [0, 8, 16]
                .into_iter()
                .map(|k| ((a >> k) & 255u32).abs_diff((b >> k) & 255u32))
                .max()
                .unwrap()
        };
        let edges: Vec<_> = (49..150)
            .filter(|&x| {
                (72..168)
                    .filter(|&y| diff(at(x - 1, y), at(x, y)) > 9)
                    .count()
                    > 72
            })
            .collect();
        println!("ding nav dividers {edges:?}");
        let mut rows = Vec::new();
        for y in 55..169 {
            let ink: Vec<_> = (10..42)
                .filter(|&x| diff(at(x, y), at(9, y)) >= 55 && !badge::red(at(x, y)))
                .collect();
            if ink.len() >= 2 {
                rows.push((y, ink[0], *ink.last().unwrap(), ink.len()));
            } else if !rows.is_empty() {
                let (t, b) = (rows[0].0, rows.last().unwrap().0);
                let l = rows.iter().map(|v| v.1).min().unwrap();
                let r = rows.iter().map(|v| v.2).max().unwrap();
                let center = (l + r) / 2;
                let mid = (t + b) / 2;
                let opaque = (t..=b)
                    .filter(|&y| diff(at(center, y), at(9, y)) >= 55)
                    .count();
                println!(
                    "ding icon band={t}..{b} x={l}..{r} peak={} mid={} center_ink={} label_rows={}",
                    rows.iter().map(|v| v.3).max().unwrap(),
                    rows[rows.len() / 2].3,
                    opaque,
                    (mid - 7..mid + 7)
                        .filter(
                            |&y| (46..83).filter(|&x| diff(at(x, y), at(9, y)) > 55).count() >= 3
                        )
                        .count()
                );
                rows.clear();
            }
        }
    }
    let read = |info: access::Navigation| {
        let v = vision::inspect_region(p, w, h, d, k, None, true, info);
        (v.count, v.unknown)
    };
    let dot = |x0: usize, y0: usize, x1: usize, y1: usize| {
        let (l, t, r, b) = (
            x0 * d / 96,
            y0 * d / 96,
            (x1 * d / 96).min(w),
            (y1 * d / 96).min(h),
        );
        if l >= r || t >= b {
            return None;
        }
        let mut q = Vec::new();
        for y in t..b {
            q.extend_from_slice(&p[y * w + l..y * w + r]);
        }
        badge::detail(&q, r - l, b - t, d)
    };
    let mut a = [w, h, 0, 0];
    let mut n = 0;
    for y in 50 * d / 96..(151 * d / 96).min(h) {
        for x in 24 * d / 96..(151 * d / 96).min(w) {
            if badge::red(p[y * w + x]) {
                n += 1;
                a[0] = a[0].min(x);
                a[1] = a[1].min(y);
                a[2] = a[2].max(x);
                a[3] = a[3].max(y);
            }
        }
    }
    println!(
        "{} red_px={n} bounds_px={a:?} auto={:?} UIA={:?} nav={:?} first={:?} second={:?}",
        APPS[k].0,
        read(Default::default()),
        read(nav),
        nav.message,
        dot(98, 64, 151, 96),
        dot(98, 96, 151, 128)
    );
}
#[test]
#[ignore = "read-only in-memory check of existing Rust hosts"]
fn observe() {
    unsafe {
        init();
        let main = FindWindowW(w(CLASS).as_ptr(), null());
        assert!(!main.is_null(), "no running Strata");
        let mut info_mon: MONITORINFO = zeroed();
        info_mon.cbSize = size_of::<MONITORINFO>() as _;
        GetMonitorInfoW(
            MonitorFromWindow(main, MONITOR_DEFAULTTONEAREST),
            &mut info_mon,
        );
        let r = info_mon.rcMonitor;
        println!(
            "host rect={:?} monitor={:?} visible={} minimized={} maximized={} foreground={} dpi={}",
            rect_of(main),
            [r.left, r.top, r.right, r.bottom],
            IsWindowVisible(main) != 0,
            IsIconic(main) != 0,
            IsZoomed(main) != 0,
            GetForegroundWindow() == main,
            GetDpiForWindow(main)
        );
        let mut info = (pid(main), Vec::<(usize, HWND)>::new());
        EnumWindows(Some(collect_hosted), &mut info as *mut _ as _);
        assert!(!info.1.is_empty(), "no existing managed client");
        for (k, h) in info.1 {
            let d = GetDpiForWindow(h) as usize;
            let id = pid(h);
            let root = GetAncestor(h, GA_ROOT);
            let addr = h as usize;
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(access::navigation(addr as _, id));
            });
            let nav = rx
                .recv_timeout(Duration::from_millis(1450))
                .ok()
                .flatten()
                .unwrap_or_default();
            let result = badge::read(h, k, None, true, nav, true);
            let state = result.as_ref().map(|v| (v.count, v.unknown));
            let alternate = badge::read(h, k, None, false, nav, true).map(|v| (v.count, v.unknown));
            println!(
                "observe {} active={} dpi={d} pipeline={state:?} initials={alternate:?} other_nav={:?}",
                APPS[k].0,
                root == main,
                nav.other
            );
            let (width, height) = if k == 0 { (76, 134) } else { (168, 216) };
            let ok = badge::small_area(
                h,
                [0, 0, (width * d / 96) as _, (height * d / 96) as _],
                |p, w, h| {
                    measure(p, w, h, d, k, nav);
                    true
                },
            );
            println!("client render={ok}");
        }
    }
}

#[test]
#[ignore = "explicitly supplied 200 percent WeCom screenshot, navigation area only"]
fn wecom_png() {
    use windows_sys::Win32::Graphics::GdiPlus as gp;
    let path = std::env::var("FW_TEST_PNG").unwrap();
    unsafe {
        let mut token = 0;
        let mut cfg: gp::GdiplusStartupInput = zeroed();
        cfg.GdiplusVersion = 1;
        assert_eq!(gp::GdiplusStartup(&mut token, &cfg, null_mut()), 0);
        let mut bitmap = null_mut();
        assert_eq!(
            gp::GdipCreateBitmapFromFile(w(&path).as_ptr(), &mut bitmap),
            0
        );
        let mut area: gp::BitmapData = zeroed();
        let rect = gp::Rect {
            X: 432,
            Y: 0,
            Width: 320,
            Height: 432,
        };
        assert_eq!(
            gp::GdipBitmapLockBits(
                bitmap,
                &rect,
                gp::ImageLockModeRead as u32,
                0x26200a,
                &mut area
            ),
            0
        );
        let mut p = Vec::new();
        for row in 0..rect.Height {
            let src = area
                .Scan0
                .cast::<u8>()
                .offset(row as isize * area.Stride as isize);
            p.extend_from_slice(std::slice::from_raw_parts(
                src.cast::<u32>(),
                rect.Width as usize,
            ));
        }
        gp::GdipBitmapUnlockBits(bitmap, &mut area);
        gp::GdipDisposeImage(bitmap as _);
        gp::GdiplusShutdown(token);
        let nav = access::Navigation {
            message: Some([12, 96, 148, 128]),
            other: Some([12, 64, 148, 96]),
        };
        measure(&p, 320, 432, 192, 4, nav);
        let mut out = Vec::new();
        for avatar in [true, false] {
            let mut raw = p.clone();
            if !avatar {
                let first = raw[104 * 320];
                raw[..104 * 320].fill(first);
            }
            let b =
                vision::inspect_region(&raw, 320, 432, 192, 4, None, avatar, Default::default());
            out.push((b.count, b.unknown));
        }
        println!("auto avatar/initials: {out:?}");
        assert_eq!(out, vec![(Some(1), false); 2]);
        let mut checks = 0;
        for first in [true, false] {
            for unread in [true, false] {
                let mut strip = p.clone();
                for row in 0..64 {
                    for col in 234..292 {
                        let pixel = p[(row + 192) * 320 + col];
                        // Retain a red counter on both non-chat buttons. The
                        // only count that should matter is on the message row.
                        if badge::red(pixel) {
                            strip[(row + 128) * 320 + col] = pixel;
                            strip[(row + 256) * 320 + col] = pixel;
                        }
                        if !unread {
                            strip[(row + 192) * 320 + col] = p[(row + 192) * 320 + 210];
                        }
                    }
                    if first {
                        for col in 0..320 {
                            strip.swap((row + 128) * 320 + col, (row + 192) * 320 + col);
                        }
                    }
                }
                for dpi in [96, 120, 144, 168, 192, 216, 240] {
                    let (w, h) = (160 * dpi / 96, 216 * dpi / 96);
                    let raw: Vec<_> = (0..w * h)
                        .map(|j| strip[(j / w * 192 / dpi) * 320 + j % w * 192 / dpi])
                        .collect();
                    let a =
                        vision::inspect_region(&raw, w, h, dpi, 4, None, false, Default::default());
                    assert_eq!(
                        a.count,
                        Some(u32::from(unread)),
                        "row_first={first} unread={unread} dpi={dpi}"
                    );
                    checks += 1;
                }
            }
        }
        println!("WeCom navigation variants: {checks} passed");
    }
}

#[test]
#[ignore = "controlled offscreen latency measurement using two test processes only"]
fn latency() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let mut app = make_host(true);
        let mut owned = Vec::new();
        for i in 0..2 {
            let (child, mut c) = tests::spawn(201 + i);
            assert_eq!(pid(c.h), child.0.id());
            c.kind = 0;
            app.choose(c);
            assert_eq!(app.items.len(), i + 1);
            app.items[i].watch.check_badges_only();
            let key = app.extra.keys[i].clone();
            app.cfg["notes"][key]["mode"] = json!(1);
            owned.push(child);
        }
        app.layout(false);
        app.arm_badges();
        SetTimer(app.h, 2, 100, None);
        let mut seed = 23u64;
        let mut results = Vec::new();
        const MODES: [usize; 7] = [2, 101, 102, 109, 110, 200, 3];
        const CAPTIONS: [&str; 7] = ["read", "one", "two", "nine", "ten", "99plus", "dot"];
        let periods = match std::env::var("STRATA_BENCH_MS").as_deref() {
            Ok("auto") => vec![0],
            Ok("100") => vec![100],
            Ok("125") => vec![125],
            Ok("150") => vec![150],
            _ => vec![100, 125, 150],
        };
        for period in periods {
            for v in &mut app.items {
                v.watch.period = period;
            }
            let mut samples = vec![vec![]; 2 * MODES.len()];
            let mut failures = 0;
            let begin = Instant::now();
            for n in 0..=100 * MODES.len() {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let jitter = if period == 0 { 145 } else { period };
                let delay = Duration::from_millis(4 + (seed >> 32) % jitter);
                let start = Instant::now();
                let mut expected = [(0, false); 2];
                let mut times = [None; 2];
                let mut elapsed = [None; 2];
                // Time from the command to change the owned source (before
                // its first read) until the real sidebar BitBlt and GDI flush.
                loop {
                    if times[0].is_none() && start.elapsed() >= delay {
                        for i in 0..2 {
                            let mode = MODES[(n + 3 * i) % MODES.len()];
                            expected[i] = match mode {
                                2 => (0, false),
                                3 => (1, true),
                                _ => ((mode - 100) as u32, false),
                            };
                            let hwnd = app.items[i].c.h;
                            assert_eq!(pid(hwnd), owned[i].0.id());
                            times[i] = Some(Instant::now());
                            assert_eq!(SendMessageW(hwnd, tests::CHANGE_BADGE, mode, 0), 1);
                        }
                    }
                    let mut msg: MSG = zeroed();
                    if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                        if msg.hwnd == app.h {
                            match msg.message {
                                WM_TIMER if msg.wParam == 3 => app.poll_due(),
                                WM_TIMER if msg.wParam == 2 => {
                                    app.pulse();
                                    app.guard();
                                    app.watch_presence();
                                }
                                BADGE => app.poll_clients(),
                                DIRTY_BADGE => {
                                    if let Some(v) = app
                                        .items
                                        .iter_mut()
                                        .find(|v| v.watches(msg.wParam, msg.lParam as HWND))
                                    {
                                        v.watch.urgent = true;
                                        app.poll_due();
                                    }
                                }
                                DRAW | DRAW_RAIL => {
                                    if msg.message == DRAW {
                                        app.paint();
                                    } else {
                                        app.paint_badges();
                                    }
                                    GdiFlush();
                                    for (i, item) in app.items.iter().enumerate() {
                                        if let Some(at) = times[i] {
                                            if elapsed[i].is_none()
                                                && !item.watch.samples.is_empty()
                                                && item.watch.stale.is_none()
                                                && (item.unread, item.watch.unknown) == expected[i]
                                            {
                                                elapsed[i] = Some(at.elapsed().as_micros() as u64);
                                            }
                                        }
                                    }
                                }
                                _ => {
                                    DispatchMessageW(&msg);
                                }
                            }
                        } else {
                            DispatchMessageW(&msg);
                        }
                    } else {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    if elapsed.iter().all(Option::is_some)
                        || start.elapsed() > delay + Duration::from_millis(900)
                    {
                        break;
                    }
                }
                if n == 0 {
                    continue;
                }
                for i in 0..2 {
                    if elapsed[i].is_none() {
                        failures += 1;
                    }
                    samples[MODES.len() * i + (n + 3 * i) % MODES.len()]
                        .push(elapsed[i].unwrap_or(900000));
                }
            }
            let mut passed = failures == 0;
            println!(
                "period_ms={period} duration_ms={} missing={failures}",
                begin.elapsed().as_millis()
            );
            for (index, values) in samples.iter_mut().enumerate() {
                values.sort();
                assert_eq!(values.len(), 100);
                let (median, p95, maximum) = (values[49], values[94], values[99]);
                let slow = values.iter().filter(|v| **v > 500000).count();
                let under100 = values.partition_point(|v| *v <= 100000);
                let under200 = values.partition_point(|v| *v <= 200000);
                println!("period={period} {} {} n=100 median_us={median} p95_us={p95} max_us={maximum} within100={under100} within200={under200} over_500ms={slow}",if index<MODES.len(){"parked"}else{"shown"},CAPTIONS[index%MODES.len()]);
                passed &= median <= 100000 && p95 <= 200000;
            }
            results.push((period, passed));
        }
        KillTimer(app.h, 3);
        KillTimer(app.h, 2);
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
        DestroyIcon(app.icon);
        println!("targets_met_by_period={results:?}");
        assert!(results.iter().any(|v| v.1));
    }
}

#[test]
#[ignore = "user requested a real DingTalk launch, never logs in or sends input"]
fn ding_entry() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let mut app = test_host();
        app.path =
            std::env::temp_dir().join(format!("strata-launch-test-{}.json", GetCurrentProcessId()));
        app.find_apps();
        app.page = 3;
        assert!(launch::supports(
            3,
            std::path::Path::new(&app.extra.paths[3])
        ));
        let path = std::path::Path::new(&app.extra.paths[3]);
        println!(
            "registered launcher = {:?} prior_visible={}",
            path.file_name(),
            scan(false).iter().filter(|c| c.kind == 3).count()
        );
        let t = Instant::now();
        app.action(Action::Platform(3));
        let mut last = String::new();
        while app.extra.wait.is_some() && t.elapsed().as_secs() <= launch::deadline(3) + 2 {
            if app.status != last {
                println!("{} ms {}", t.elapsed().as_millis(), app.status);
                last = app.status.clone();
            }
            settle(&mut app, 220);
            app.periodic();
        }
        let attached = app.items.iter().any(|v| v.c.kind == 3);
        println!(
            "{} ms attached={attached}, status={}",
            t.elapsed().as_millis(),
            app.status
        );
        if let Some(v) = app.items.first() {
            println!(
                "class={}, dpi={}",
                detect::class(v.c.h),
                GetDpiForWindow(v.c.h)
            );
        }
        settle(&mut app, 700);
        let layout = attached && check_layout(&app, "launch", Some(0));
        let restored = app.restore_all();
        settle(&mut app, 400);
        app.cleanup();
        DestroyWindow(app.h);
        DestroyIcon(app.icon);
        let _ = fs::remove_file(&app.path);
        assert!(layout && restored);
    }
}

// Drive only the test host's geometry. Real client contents are not recorded.
// Each run covers about 9 s without lifting the pointer. Compare thirds,
// including the first and last 3 s; don't discard slow or startup frames.
unsafe fn sustained(mut app: Box<App>, label: &str) -> (Box<App>, bool) {
    let h = app.h;
    let index = app.selected;
    let mut base: RECT = zeroed();
    GetWindowRect(h, &mut base);
    let width = base.right - base.left;
    let height = base.bottom - base.top;
    let mut ok = true;
    for moving in [true, false] {
        host::RESIZE_COST.with(|c| c.borrow_mut().clear());
        let mut totals: [Vec<u128>; 3] = Default::default();
        let mut gaps: [Vec<u128>; 3] = Default::default();
        let mut stages: [Vec<u128>; 3] = Default::default();
        let mut slow_queue = Vec::new();
        let mut peak_messages = 0;
        let mut release = None;
        let mut count = 0;
        let mut redraws = 0;
        let mut limit = 0;
        let mut gdi = [0; 4];
        let mut exact = true;
        let anchor = POINT {
            x: base.left + width / 2,
            y: base.top + 24,
        };
        let mut travel = caption::Travel::new(base, anchor, 2);
        let mut limits: MINMAXINFO = zeroed();
        placement::limit(h, &mut limits);
        let mut border = caption::Border::new(HTBOTTOMRIGHT, base, anchor, limits.ptMinTrackSize);
        app = desktop::during(app, || {
            SendMessageW(h, WM_ENTERSIZEMOVE, 0, 0);
            let start = Instant::now();
            let mut last = start;
            let mut previous = 3;
            let mut message: MSG = zeroed();
            loop {
                let now = Instant::now();
                let elapsed = now - start;
                let bin = elapsed.as_millis() as usize / 3000;
                if bin >= 3 {
                    break;
                }
                if bin != previous {
                    gdi[bin] = GetGuiResources(GetCurrentProcess(), 0);
                    previous = bin;
                }
                // A normal position, then partial off-screen occlusion and
                // return. The entire pointer path stays on our test target.
                let phase = elapsed.as_secs_f64() * std::f64::consts::TAU / 1.55;
                let dx = (phase.sin() * 395.0).round() as i32;
                let dy = (2.0 * phase).sin() * 85.0;
                let shrink = ((1.0 - phase.cos()) * 82.0).round() as i32;
                let expected = if moving {
                    ok &= travel.apply(
                        h,
                        POINT {
                            x: anchor.x + dx,
                            y: anchor.y + dy as i32,
                        },
                    );
                    [
                        base.left + dx,
                        base.top + dy as i32,
                        base.right + dx,
                        base.bottom + dy as i32,
                    ]
                } else {
                    ok &= border.apply(
                        h,
                        POINT {
                            x: anchor.x - shrink,
                            y: anchor.y - shrink / 2,
                        },
                    );
                    [
                        base.left,
                        base.top,
                        base.right - shrink,
                        base.bottom - shrink / 2,
                    ]
                };
                let applied = Instant::now();
                let mut pumped = 0;
                while pumped < 64 {
                    let take = Instant::now();
                    let ready = PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0;
                    let cost = take.elapsed();
                    if cost.as_millis() >= 25 {
                        slow_queue.push(("wait", 0, cost.as_micros()));
                    }
                    if !ready {
                        break;
                    }
                    if message.hwnd == h && matches!(message.message, DRAW | WM_PAINT) {
                        redraws += 1;
                    }
                    let work = Instant::now();
                    DispatchMessageW(&message);
                    let cost = work.elapsed();
                    if cost.as_millis() >= 25 {
                        // Record the event class on the host only. No event payloads.
                        let event = if message.hwnd == h {
                            message.message
                        } else {
                            0
                        };
                        slow_queue.push(("dispatch", event, cost.as_micros()));
                    }
                    pumped += 1;
                }
                peak_messages = peak_messages.max(pumped);
                if pumped == 64 {
                    limit += 1;
                }
                count += pumped;
                let dispatched = Instant::now();
                GdiFlush();
                let got = rect_of(h);
                exact &= got.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1);
                let finish = Instant::now();
                stages[0].push((applied - now).as_micros());
                stages[1].push((dispatched - applied).as_micros());
                stages[2].push((finish - dispatched).as_micros());
                totals[bin].push((finish - now).as_micros());
                gaps[bin].push((finish - last).as_micros());
                last = finish;
                if let Some(rest) = Duration::from_millis(16).checked_sub(finish - now) {
                    std::thread::sleep(rest);
                }
            }
            gdi[3] = GetGuiResources(GetCurrentProcess(), 0);
            release = Some(Instant::now());
            if moving {
                ok &= travel.apply(h, anchor);
            } else {
                ok &= SetWindowPos(
                    h,
                    null_mut(),
                    base.left,
                    base.top,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                ) != 0;
            }
            SendMessageW(h, WM_EXITSIZEMOVE, 0, 0);
        });
        app.sync_extra();
        app.place_windows(false, !moving);
        let release_cost = release.unwrap().elapsed().as_micros();
        app.poll_clients();
        settle(&mut app, 340);
        let fit = rect_of(app.items[index].c.h) == rect_of(app.items[index].frame)
            && rect_of(h) == [base.left, base.top, base.right, base.bottom];
        let name = if moving { "caption" } else { "size" };
        println!("release client={label} op={name} fit_us={release_cost}");
        for (stage, mut data) in ["apply", "dispatch", "flush"].into_iter().zip(stages) {
            data.sort_unstable();
            let n = data.len();
            if n > 0 {
                let p95 = data[(n * 95).div_ceil(100) - 1];
                let peak = data[n - 1];
                println!("latency client={label} op={name} stage={stage} n={n} p95_us={p95} max_us={peak}");
            }
        }
        if !moving {
            host::RESIZE_COST.with(|cost| {
                let rows = cost.take();
                let n = rows.len();
                if n != 0 {
                    for (index, stage) in ["frame", "clip", "submit", "total"].iter().enumerate() {
                        let mut timings = rows.iter().map(|t| t[index]).collect::<Vec<_>>();
                        timings.sort_unstable();
                        let low = timings[n/2];
                        let p95 = timings[(n*95).div_ceil(100)-1];
                        let peak = timings[n-1];
                        println!("reflow client={label} stage={stage} n={n} median_us={low} p95_us={p95} max_us={peak}");
                    }
                }
            });
        }
        for i in 0..3 {
            totals[i].sort_unstable();
            gaps[i].sort_unstable();
            let n = totals[i].len();
            if n == 0 {
                ok = false;
                continue;
            }
            println!("sustained client={label} op={name} interval={} n={n} median_us={} p95_us={} max_us={} over50={} gap95_us={}",i+1, totals[i][(n-1)/2],totals[i][(n*95).div_ceil(100)-1],totals[i][n-1],totals[i].iter().filter(|&&n|n>50000).count(),gaps[i][(n*95).div_ceil(100)-1]);
        }
        println!("queue_delays client={label} op={name} ms25={slow_queue:?}");
        println!("sustained client={label} op={name} messages={count} peak={peak_messages} cap_hits={limit} draws={redraws} gdi={gdi:?} precise={exact} restored={fit}");
        ok &= fit && exact && IsHungAppWindow(app.items[index].c.h) == 0;
    }
    (app, ok)
}
