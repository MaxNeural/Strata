//! Local diagnostics. Never read editor contents, send user input or capture chats.
use super::*;

#[test]
#[ignore = "read-only, drag the running Strata from a WeCom title blank"]
fn work_drag() {
    unsafe {
        init();
        let h = FindWindowW(w(CLASS).as_ptr(), null());
        assert!(!h.is_null(), "start Strata");
        let mut list = (pid(h), Vec::<(usize, HWND)>::new());
        EnumWindows(Some(collect_hosted), &mut list as *mut _ as _);
        let &(_, client) = list
            .1
            .iter()
            .find(|&&(k, c)| k == 4 && GetAncestor(c, GA_ROOT) == h)
            .expect("select WeCom");
        let frame = GetParent(client);
        let tid = GetWindowThreadProcessId(h, null_mut());
        let initial = rect_of(h);
        let mut last = initial;
        let mut changes = 0;
        let mut held = 0;
        let mut worst = 0;
        let mut max_drop = 0;
        let mut samples = 0;
        let limit = std::env::var("STRATA_CHECK_SECONDS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(35)
            .clamp(5, 90);
        let start = Instant::now();
        let mut moved = start;
        println!(
            "ready foreground={} origin={:?} dpi={}",
            GetForegroundWindow() == h,
            initial,
            GetDpiForWindow(h)
        );
        while start.elapsed() < Duration::from_secs(limit) {
            if pid(h) != list.0 || GetParent(client) != frame || GetParent(frame) != h {
                break;
            }
            let mut gui: GUITHREADINFO = zeroed();
            gui.cbSize = size_of::<GUITHREADINFO>() as _;
            let capture = GetGUIThreadInfo(tid, &mut gui) != 0 && gui.hwndCapture == h;
            // Discard a sample spanning a host move instead of comparing
            // rectangles that belong to different display frames.
            let a = rect_of(h);
            let f = rect_of(frame);
            let c = rect_of(client);
            if a == rect_of(h) && f == rect_of(frame) && IsIconic(h) == 0 {
                samples += 1;
                held += usize::from(capture);
                for n in 0..4 {
                    worst = worst.max((f[n] - c[n]).abs());
                }
                if a != last {
                    moved = Instant::now();
                    changes += 1;
                    last = a;
                    max_drop =
                        max_drop.max((a[0] - initial[0]).abs().max((a[1] - initial[1]).abs()));
                }
                if !capture && changes > 0 && moved.elapsed() > Duration::from_millis(1200) {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        println!("positions={changes} max_travel_px={max_drop} samples={samples} captured_samples={held} worst_offset_px={worst} final={last:?}");
        assert!(
            changes > 0
                && held > 0
                && max_drop > 4
                && worst == 0
                && rect_of(frame) == rect_of(client)
                && GetParent(frame) == h
        );
    }
}

#[test]
#[ignore = "read-only hit testing on the top of the attached WeCom window"]
fn work_header_hits() {
    unsafe {
        init();
        let main = FindWindowW(w(CLASS).as_ptr(), null());
        assert!(!main.is_null());
        let mut list = (pid(main), Vec::<(usize, HWND)>::new());
        EnumWindows(Some(collect_hosted), &mut list as *mut _ as _);
        let &(_, client) = list
            .1
            .iter()
            .find(|&&(k, h)| k == 4 && GetAncestor(h, GA_ROOT) == main)
            .or_else(|| list.1.iter().find(|&&(k, _)| k == 4))
            .expect("attach WeCom");
        let active = GetAncestor(client, GA_ROOT) == main;
        let [l, t, r, _] = rect_of(client);
        let d = GetDpiForWindow(main) as i32;
        let mut offset = POINT { x: 0, y: 0 };
        ClientToScreen(main, &mut offset);
        let width = (r - l) * 96 / d;
        println!(
            "profile={} width={width} dpi={d} side={} active={active}",
            detect::class(client),
            l - offset.x
        );
        let mut ranges = Vec::new();
        for y in [
            3, 5, 9, 14, 16, 17, 18, 21, 23, 24, 25, 26, 30, 37, 46, 48, 49, 50, 51, 52, 58,
        ] {
            ranges.clear();
            for x in (1..width).step_by(4) {
                let p = POINT {
                    x: l + x * d / 96,
                    y: t + y * d / 96,
                };
                let lp = ((p.y as u16 as isize) << 16) | (p.x as u16 as isize);
                let mut hit = 0;
                if SendMessageTimeoutW(
                    client,
                    WM_NCHITTEST,
                    0,
                    lp,
                    SMTO_ABORTIFHUNG | SMTO_BLOCK,
                    60,
                    &mut hit,
                ) == 0
                {
                    println!("native unavailable at {x},{y}");
                    return;
                }
                let host = if active {
                    SendMessageW(main, WM_NCHITTEST, 0, lp)
                } else {
                    -1
                };
                if ranges.last().is_none_or(|&(_, a, b)| (a, b) != (hit, host)) {
                    ranges.push((x, hit, host));
                }
            }
            println!("row={y} (start,native,host)={ranges:?}");
        }
    }
}

unsafe extern "system" fn overlays(hwnd: HWND, ctx: LPARAM) -> BOOL {
    let (main, clients) = &*(ctx as *const (HWND, Vec<(usize, HWND)>));
    if let Some(&(kind, target)) = clients.iter().find(|(_, w)| pid(*w) == pid(hwnd)) {
        let cl = detect::class(hwnd);
        let rect = rect_of(hwnd);
        let owner = GetWindow(hwnd, GW_OWNER);
        if (IsWindowVisible(hwnd) != 0 && rect[2] - rect[0] >= 140)
            || matches!(cl.as_str(), "PerryShadowWnd" | "TitleBarWindow")
        {
            println!("{} secondary={} visible={} rect={rect:?} parent_class={} owner={} owner_client={} owner_id_matches={} ancestor_is_host={} styles={:08x}/{:08x}",
                APPS[kind].0,cl,IsWindowVisible(hwnd)!=0,detect::class(GetParent(hwnd)),detect::class(owner),owner==target,pid(owner)==pid(target),GetAncestor(hwnd,GA_ROOT)==*main,GetWindowLongW(hwnd,GWL_STYLE),GetWindowLongW(hwnd,GWL_EXSTYLE));
        }
    }
    1
}
#[test]
#[ignore = "read-only rectangles of related title bars and frame windows"]
fn inspect_overlay() {
    unsafe {
        init();
        let h = FindWindowW(w(CLASS).as_ptr(), null());
        assert!(!h.is_null());
        let mut list = (pid(h), Vec::<(usize, HWND)>::new());
        EnumWindows(Some(collect_hosted), &mut list as *mut _ as _);
        let ctx = (h, list.1);
        println!("host={:?}", rect_of(h));
        EnumWindows(Some(overlays), &ctx as *const _ as _);
        for &(k, wnd) in &ctx.1 {
            println!("{}", describe(h, k, wnd));
            inspect_border(h, wnd);
            if GetAncestor(wnd, GA_ROOT) != h {
                continue;
            }
            let fr = GetParent(wnd);
            let r = rect_of(wnd);
            let m = rect_of(h);
            let mut client: RECT = zeroed();
            GetClientRect(wnd, &mut client);
            let mut origin: POINT = zeroed();
            ClientToScreen(wnd, &mut origin);
            println!(
                "frame={:?} child={:?} content_origin={:?} client_wh={:?} host_style={:x} ext={:x}",
                rect_of(fr),
                r,
                [origin.x, origin.y],
                [client.right, client.bottom],
                GetWindowLongW(h, GWL_STYLE),
                GetWindowLongW(h, GWL_EXSTYLE)
            );
            // Inspect the exact title positions used by the desktop drag
            // trials on the deployed binary. No mouse messages are sent.
            let d = placement::layout_scale(h);
            let mut pt = POINT { x: 0, y: 0 };
            ClientToScreen(h, &mut pt);
            for (x, y) in [(550, 15), (642, 14), (820, 18)] {
                let p = POINT {
                    x: pt.x + x * d / 96,
                    y: pt.y + y * d / 96,
                };
                let at = WindowFromPoint(p);
                let lp = ((p.y as u16 as isize) << 16) | (p.x as u16 as isize);
                let mut reply = 0usize;
                let hit = SendMessageTimeoutW(
                    h,
                    WM_NCHITTEST,
                    0,
                    lp,
                    SMTO_ABORTIFHUNG | SMTO_BLOCK,
                    120,
                    &mut reply,
                ) != 0
                    && reply == HTCAPTION as usize;
                println!("deployed kind={k} x_dip={x} y_dip={y} caption={hit} target_host={} maximized={} foreground={}",at==h, IsZoomed(h)!=0,GetForegroundWindow()==h);
            }
            for (name, x, y) in [
                ("top", m[0] + 560, m[1] + 6),
                ("min", m[2] - 180, m[1] + 24),
                ("edge", m[0] + 3, m[1] + 270),
                ("rail", m[0] + 438, m[1] + 500),
                ("outer", m[2] - 4, m[1] + 610),
                ("grip", m[2] - 6, m[3] - 6),
            ] {
                let at = WindowFromPoint(POINT { x, y });
                println!(
                    "{name} at={} owner={} is_host={} is_child={} hit_rect={:?}",
                    if pid(at) == pid(h) || pid(at) == pid(wnd) {
                        detect::class(at)
                    } else {
                        "outside".into()
                    },
                    detect::class(GetWindow(at, GW_OWNER)),
                    at == h,
                    member(wnd, at),
                    rect_of(at)
                );
            }
        }
    }
}
unsafe fn inspect_border(h: HWND, wnd: HWND) {
    let mut rr: RECT = zeroed();
    GetClientRect(wnd, &mut rr);
    let d = placement::layout_scale(h);
    let mut client = POINT { x: 0, y: 0 };
    ClientToScreen(h, &mut client);
    let r = rect_of(h);
    let mask = CreateRectRgn(0, 0, 0, 0);
    let ty = GetWindowRgn(wnd, mask);
    let mut box_r: RECT = zeroed();
    GetRgnBox(mask, &mut box_r);
    let side = (0..40).find(|x| PtInRegion(mask, *x, rr.bottom / 2) != 0);
    DeleteObject(mask);
    let dc = GetDC(wnd);
    let px = |x, y| {
        if dc.is_null() {
            return u32::MAX;
        }
        let color = GetPixel(dc, x, y);
        if color == u32::MAX {
            color
        } else {
            color.swap_bytes() >> 8
        }
    };
    let xs = [
        0, 1, 3, 5, 6, 8, 10, 12, 13, 14, 15, 16, 18, 20, 25, 27, 29, 34, 44,
    ];
    let left = xs.map(|x| px(x, rr.bottom / 2));
    let top = xs.map(|y| px(rr.right / 3, y));
    let right = xs.map(|x| px(rr.right - 1 - x, rr.bottom / 2));
    let bottom = xs.map(|y| px(29 * d / 96, rr.bottom - 1 - y));
    if !dc.is_null() {
        ReleaseDC(wnd, dc);
    }
    println!("host_client_offset={:?} hwnd_region={ty} region_box={:?} child_inset={side:?} left={left:06x?} top={top:06x?} right={right:06x?} bottom={bottom:06x?}",[client.x-r[0],client.y-r[1]],[box_r.left,box_r.top,box_r.right,box_r.bottom]);
}

unsafe fn member(root: HWND, h: HWND) -> bool {
    !h.is_null() && (h == root || IsChild(root, h) != 0)
}
unsafe fn describe(main: HWND, k: usize, h: HWND) -> String {
    let fr = GetParent(h);
    let m = rect_of(main);
    let r = rect_of(h);
    let f = rect_of(fr);
    let d = placement::layout_scale(main);
    let mut gui: GUITHREADINFO = zeroed();
    gui.cbSize = size_of::<GUITHREADINFO>() as _;
    let known = GetGUIThreadInfo(GetWindowThreadProcessId(h, null_mut()), &mut gui) != 0;
    let class = |x: HWND| {
        if x.is_null() {
            "-".to_string()
        } else if x == main {
            "host".to_string()
        } else if x == fr {
            "frame".into()
        } else if member(h, x) || pid(x) == pid(h) {
            detect::class(x)
        } else {
            "other".to_string()
        }
    };
    let active = GetAncestor(h, GA_ROOT) == main;
    let fg = GetForegroundWindow() == main;
    let mut s=format!("{} active={active} fg={fg} parent_min={} iconic={} visible={} enabled={} delta={:?} focus={} caret={} known={known} capture={} style={:x}", APPS[k].0,
      IsIconic(main)!=0, IsIconic(h)!=0,IsWindowVisible(h)!=0,IsWindowEnabled(h)!=0,
      std::array::from_fn::<_,4,_>(|i|r[i]-f[i]), class(gui.hwndFocus),class(gui.hwndCaret),class(gui.hwndCapture),GetWindowLongW(h,GWL_STYLE));
    if active && IsIconic(main) == 0 {
        let at = |x, y| class(WindowFromPoint(POINT { x, y }));
        let min = at(m[2] - 90 * d / 96, m[1] + 12 * d / 96);
        let entry = at(f[2] - (f[2] - f[0]) / 4, f[3] - 90 * d / 96);
        let dc = GetDC(h);
        let color = |x, y| {
            if dc.is_null() {
                return 0xffffffff;
            }
            let bgr = GetPixel(dc, x, y * d / 96);
            if bgr == u32::MAX {
                bgr
            } else {
                bgr.swap_bytes() >> 8
            }
        };
        let w = r[2] - r[0];
        let c = [
            color(w / 3, 14),
            color(w * 38 / 100, 16),
            color(w * 78 / 100, 14),
            color(w - 181 * d / 96, 14),
            color(w - 137 * d / 96, 12),
            color(24 * d / 96, 15),
        ];
        if !dc.is_null() {
            ReleaseDC(h, dc);
        }
        s.push_str(&format!(
            " min_at={min} editor_at={entry} title_rgb={c:06x?}"
        ));
    }
    s
}
#[test]
#[ignore = "read-only style, focus, hit testing and title colors of managed windows"]
fn inspect_frames() {
    unsafe {
        init();
        let h = FindWindowW(w(CLASS).as_ptr(), null());
        assert!(!h.is_null());
        let sheet = FindWindowExW(h, null_mut(), w("Strata.Dialog").as_ptr(), null());
        let modal = GetLastActivePopup(h);
        let has_dialog = !modal.is_null() && modal != h && pid(modal) == pid(h);
        println!(
            "host enabled={} modal={} sheet={:?}",
            IsWindowEnabled(h) != 0,
            has_dialog,
            (!sheet.is_null()).then(|| rect_of(sheet))
        );
        let time = std::env::var("STRATA_CHECK_SECONDS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
            .min(200);
        let t = Instant::now();
        let mut list = (pid(h), Vec::<(usize, HWND)>::new());
        EnumWindows(Some(collect_hosted), &mut list as *mut _ as _);
        let mut previous = vec![String::new(); list.1.len()];
        println!("clients={}", list.1.len());
        loop {
            if IsWindow(h) == 0 || pid(h) != list.0 {
                break;
            }
            for (i, (k, wnd)) in list.1.iter().copied().enumerate() {
                if IsWindow(wnd) == 0 || pid(GetParent(wnd)) != list.0 {
                    continue;
                }
                let s = describe(h, k, wnd);
                if s != previous[i] {
                    println!("ms={} {s}", t.elapsed().as_millis());
                    previous[i] = s
                }
            }
            if t.elapsed().as_secs() >= time {
                break;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
    }
}

unsafe fn check_min_target(app: &App, c: &Candidate) -> bool {
    let d = placement::layout_scale(app.h);
    let r = rect_of(app.h);
    let fr = GetParent(c.h);
    let f = rect_of(fr);
    let p = POINT {
        x: r[2] - 90 * d / 96,
        y: r[1] + chrome::BUTTON_HEIGHT * d / 192,
    };
    let mask = CreateRectRgn(0, 0, 0, 0);
    let exposed = GetWindowRgn(fr, mask) > 0 && PtInRegion(mask, p.x - f[0], p.y - f[1]) == 0;
    DeleteObject(mask);
    let target = WindowFromPoint(p);
    let fg = GetForegroundWindow() == app.h;
    let focused = member(c.h, GetFocus());
    let over = if target == app.h {
        "host".into()
    } else if pid(target) == c.pid || pid(target) == pid(app.h) {
        detect::class(target)
    } else {
        "outside".into()
    };
    println!(
        "{} min_window={over} exposed={exposed} foreground={fg} client_focus={focused} iconic={}",
        c.platform(),
        IsIconic(c.h) != 0
    );
    exposed
        && IsIconic(c.h) == 0
        && GetParent(fr) == app.h
        && (target == app.h || !fg && over == "outside")
        && (c.kind != 4 || !fg || focused)
}

unsafe fn inspect_title(app: &App, c: &Candidate) -> bool {
    let rect = rect_of(app.h);
    let f = rect_of(GetParent(c.h));
    let d = placement::layout_scale(app.h);
    let dc = GetDC(app.h);
    if dc.is_null() {
        return false;
    }
    let rgb = |x, y| {
        let bgr = GetPixel(dc, x - rect[0], y * d / 96);
        if bgr == u32::MAX {
            bgr
        } else {
            bgr.swap_bytes() >> 8
        }
    };
    let middle = (f[0] + f[2]) / 2;
    if app.caption_profile().fused() {
        let profile = app.caption_profile();
        let screen = GetDpiForWindow(app.h) as i32;
        let title = chrome::Title::window(app.h, profile, f[2] - f[0], d);
        let [corner, _, drag] = title.holes();
        let header = app.items[app.selected].chrome.color();
        let n = |dip| dip * screen / 96;
        let chrome_x = f[0] + corner[0] + 2 * d / 96;
        let corner_colors = [
            rgb(chrome_x, 9),
            rgb(chrome_x, 17),
            rgb(chrome_x, profile.button_height() - 4),
        ];
        let aligned = f[1] == rect[1] && f[2] == rect[2];
        let match_rgb = |a: u32, b: u32| {
            a != u32::MAX
                && b != u32::MAX
                && [0, 8, 16]
                    .into_iter()
                    .all(|k| ((a >> k) & 255u32).abs_diff((b >> k) & 255u32) <= 5)
        };
        let mut ok = aligned
            && header
                .is_some_and(|main| corner_colors.iter().all(|&sample| match_rgb(sample, main)));
        if drag[2] > drag[0] {
            let paint = rgb(f[0] + (drag[0] + drag[2]) / 2, 14);
            ok &= header.is_some_and(|main| match_rgb(main, paint));
        }
        let mut policy = 0;
        if GetWindowDisplayAffinity(c.h, &mut policy) != 0 && policy != 0
            || GetWindowDisplayAffinity(app.h, &mut policy) != 0 && policy != 0
        {
            ReleaseDC(app.h, dc);
            return false;
        }
        // Only compare solid fills along the empty top margin. No window
        // images, labels, message strings, user names or avatars are recorded.
        let client_dc = GetDC(c.h);
        if client_dc.is_null() {
            ReleaseDC(app.h, dc);
            return false;
        }
        let swatch = |x: i32, y: i32| {
            let p = GetPixel(client_dc, x, n(y));
            if p == u32::MAX {
                p
            } else {
                p.swap_bytes() >> 8
            }
        };
        let mut probes = Vec::new();
        if IsZoomed(app.h) == 0 {
            for x in [36, 110, 218, 240] {
                let a = rgb(f[0] + n(x), 1);
                let b = swatch(n(x), 5);
                probes.push((x, a, b));
                ok &= match_rgb(a, b);
            }
        }
        let beside = swatch(corner[0] - n(7), 4);
        ok &= header.is_some_and(|p| match_rgb(p, beside));
        println!("native_title profile={profile:?} frame_y={} button_rgb={corner_colors:06x?} edge_to_native={probes:06x?} caption={header:06x?} adjacent={beside:06x} aligned={aligned} match={ok}",f[1]-rect[1]);
        ReleaseDC(c.h, client_dc);
        ReleaseDC(app.h, dc);
        return ok;
    }
    let samples = [
        rgb(f[0] + 40 * d / 96, 4),
        rgb(middle, 4),
        rgb(middle, 15),
        rgb(f[2] - 116 * d / 96, 16),
    ];
    let grips = [
        GetPixel(dc, rect[2] - rect[0] - 2, (rect[3] - rect[1]) / 2),
        GetPixel(dc, middle - rect[0], rect[3] - rect[1] - 2),
    ]
    .map(|bgr| {
        if bgr == u32::MAX {
            bgr
        } else {
            bgr.swap_bytes() >> 8
        }
    });
    ReleaseDC(app.h, dc);
    let color = app.items[app.selected].chrome.color();
    let matching = color.is_some_and(|t| samples.iter().chain(&grips).all(|&px| px == t));
    println!(
        "{} sampled={:06x?} host_caption_pixels={samples:06x?} right_bottom={grips:06x?} matched={matching}",
        c.platform(),
        color
    );
    matching
}

#[test]
#[ignore = "temporary host, direct clicks on Strata only; no client input"]
fn caption_cycle() {
    unsafe {
        init();
        let _com = notify::Apartment::enter();
        let before = standalone_clients();
        let strict = std::env::var_os("STRATA_FRAME_FOREGROUND").is_some();
        let mut app = if strict {
            make_host_with_style(false, WS_EX_APPWINDOW)
        } else {
            test_host()
        };
        // Windows can decline a foreground request. Allow activation of the
        // diagnostic host, and never treat an occluded hit test as evidence.
        let wait_foreground = |app: &mut App| {
            if !strict {
                return true;
            }
            let t = Instant::now();
            while GetForegroundWindow() != app.h && t.elapsed() < Duration::from_secs(12) {
                settle(app, 90);
            }
            if GetForegroundWindow() != app.h {
                return false;
            }
            settle(app, 150);
            true
        };
        app.cfg["badge"] = json!(false);
        // Match the reported 1302 x 770 DIP window where the work area permits.
        let d = GetDpiForWindow(app.h) as i32;
        let mut work: RECT = zeroed();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as _, 0) != 0 {
            let width = (1302 * d / 96).min(work.right - work.left);
            let height = (770 * d / 96).min(work.bottom - work.top);
            SetWindowPos(
                app.h,
                null_mut(),
                (work.left + work.right - width) / 2,
                (work.top + work.bottom - height) / 2,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            println!("host_size={width}x{height} dpi={d}");
        }
        let mut ok = true;
        for (c, _) in &before {
            app.choose(c.clone());
            app.layout(true);
            settle(&mut app, 360);
        }
        for (c, _) in &before {
            let Some(i) = app
                .items
                .iter()
                .position(|v| v.c.identity() == c.identity())
            else {
                println!("{} failed attach", c.platform());
                ok = false;
                continue;
            };
            app.show();
            ok &= wait_foreground(&mut app);
            app.action(Action::Select(i));
            settle(&mut app, 720);
            app.paint();
            println!("{}", describe(app.h, c.kind, c.h));
            inspect_border(app.h, c.h);
            let matched = inspect_title(&app, c);
            if GetForegroundWindow() == app.h || app.caption_profile().fused() {
                ok &= matched;
            }
            let ctx = (app.h, vec![(c.kind, c.h)]);
            EnumWindows(Some(overlays), &ctx as *const _ as _);
            ok &= (!strict || GetForegroundWindow() == app.h) && check_min_target(&app, c);
            if c.kind != 4 {
                continue;
            }
            for cycle in 1..=3 {
                let Some(events) = diagnostic::click(&app, Action::Min) else {
                    println!("missing Strata min hit area");
                    ok = false;
                    break;
                };
                // Only exercise our own HWND's dispatch path. Hit testing
                // above is independent of the simulated press and release.
                app = diagnostic::step(app, &events);
                let minimized = IsIconic(app.h) != 0;
                app.layout(false);
                settle(&mut app, 220);
                let child_min = IsIconic(c.h) != 0;
                println!("cycle={cycle} one_click_min={minimized} child_iconic={child_min}");
                ok &= minimized && !child_min;
                app.show();
                ok &= wait_foreground(&mut app);
                app.layout(true);
                settle(&mut app, 550);
                app.paint();
                println!("restored {}", describe(app.h, c.kind, c.h));
                ok &= (!strict || GetForegroundWindow() == app.h) && check_min_target(&app, c);
            }
        }
        // Return to WeChat from WeCom to detect stale edges or caption colors.
        if let Some((c, _)) = before.iter().find(|(c, _)| c.kind == 0) {
            if let Some(i) = app.items.iter().position(|v| v.c.h == c.h) {
                app.action(Action::Select(i));
                settle(&mut app, 640);
                app.paint();
                println!("reselect {}", describe(app.h, c.kind, c.h));
                inspect_border(app.h, c.h);
                let matched = inspect_title(&app, c);
                ok &= (!strict || GetForegroundWindow() == app.h)
                    && check_min_target(&app, c)
                    && (matched || GetForegroundWindow() != app.h);
            }
        }
        while !app.restore_all() {
            settle(&mut app, 300);
        }
        settle(&mut app, 530);
        app.cleanup();
        DestroyWindow(app.h);
        DestroyIcon(app.icon);
        for (c, s) in &before {
            ok &= State::get(c).is_some_and(|after| s.compare(&after, c.kind));
        }
        assert!(ok, "check focus, hit testing and restore results above");
    }
}
