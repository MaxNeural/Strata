//! WeChat's HWND can fill its frame while the actual content is inset.
//! Only read the solid strip inside its navigation rail and Strata's own
//! exposed paint. Never capture the desktop, a conversation or an image.
use super::*;

// Distances from the physical left, right and bottom edges, in that order.
type Margins = [i32; 3];

unsafe fn outline(main: HWND) -> bool {
    let read = |attr| {
        let mut value = 0u32;
        let hr = DwmGetWindowAttribute(
            main,
            attr as _,
            std::ptr::from_mut(&mut value).cast(),
            size_of::<u32>() as _,
        );
        (hr >= 0).then_some(value)
    };
    let border = read(DWMWA_BORDER_COLOR);
    let rounding = read(DWMWA_WINDOW_CORNER_PREFERENCE);
    let r = rect_of(main);
    let (w, h) = (r[2] - r[0], r[3] - r[1]);
    let mask = CreateRectRgn(0, 0, 0, 0);
    if mask.is_null() {
        return false;
    }
    let region = GetWindowRgn(main, mask);
    let corners = if IsZoomed(main) != 0 {
        region == 0
    } else {
        region > 1
            && [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)]
                .into_iter()
                .all(|(x, y)| PtInRegion(mask, x, y) == 0)
            && [(0, h / 2), (w - 1, h / 2), (w / 2, 0), (w / 2, h - 1)]
                .into_iter()
                .all(|(x, y)| PtInRegion(mask, x, y) != 0)
    };
    DeleteObject(mask);
    println!("host_outline border={border:?} rounding={rounding:?} corners_ok={corners}");
    corners
        && border.is_none_or(|v| v == DWMWA_COLOR_NONE)
        && rounding.is_none_or(|v| v == DWMWCP_DONOTROUND as u32)
}

fn expected(native: Margins, grip: i32) -> Margins {
    [native[0], native[1].max(grip), native[2].max(grip)]
}

fn close(a: u32, b: u32) -> bool {
    a != u32::MAX
        && b != u32::MAX
        && [0, 8, 16]
            .into_iter()
            .all(|s| ((a >> s) & 255u32).abs_diff((b >> s) & 255u32) <= 4)
}

unsafe fn client_box(hwnd: HWND) -> Option<[i32; 4]> {
    let mut r = zeroed();
    let mut origin = POINT { x: 0, y: 0 };
    if GetClientRect(hwnd, &mut r) == 0 || ClientToScreen(hwnd, &mut origin) == 0 {
        return None;
    }
    let mut end = POINT {
        x: r.right,
        y: r.bottom,
    };
    (ClientToScreen(hwnd, &mut end) != 0).then_some([origin.x, origin.y, end.x, end.y])
}

// Keep GDI cleanup outside the checks. Early returns must also be safe
// while four real client windows are still attached to a test host.
unsafe fn probe(main: HWND, child: HWND, stage: &str) -> bool {
    let frame = GetParent(child);
    let mut affinity = 0;
    if frame.is_null()
        || GetParent(frame) != main
        || pid(frame) != pid(main)
        || IsIconic(main) != 0
        || IsWindowVisible(child) == 0
        || !GetPropW(main, w("FW.Modal").as_ptr()).is_null()
        || (GetWindowDisplayAffinity(main, &mut affinity) != 0 && affinity != 0)
        || (GetWindowDisplayAffinity(child, &mut affinity) != 0 && affinity != 0)
    {
        return false;
    }
    let Some(host) = client_box(main) else {
        return false;
    };
    let Some(content) = client_box(child) else {
        return false;
    };
    let f = rect_of(frame);
    let d = placement::layout_scale(main);
    let px = |dip: i32| dip * d / 96;
    let (width, height) = (f[2] - f[0], f[3] - f[1]);
    let native = [content[0] - f[0], f[2] - content[2], f[3] - content[3]];
    let dx = f[0] - host[0];
    if f != rect_of(child)
        || f[1..] != host[1..]
        || ![px(sidebar::NARROW), px(sidebar::WIDE)].contains(&dx)
        || width < px(320)
        || height < px(180)
        || native.iter().any(|&n| !(0..=px(24)).contains(&n))
        || !(0..=px(24)).contains(&(content[1] - f[1]))
    {
        println!("wechat_edges stage={stage} invalid_geometry host={host:?} frame={f:?} content={content:?}");
        return false;
    }
    let zoomed = IsZoomed(main) != 0;
    let want = expected(native, if zoomed { 0 } else { px(3).max(2) });
    let region = CreateRectRgn(0, 0, 0, 0);
    if region.is_null() {
        return false;
    }
    if GetWindowRgn(frame, region) <= 1 {
        DeleteObject(region);
        return false;
    }
    let host_dc = GetDC(main);
    let nav_dc = GetDC(child);
    if host_dc.is_null() || nav_dc.is_null() {
        if !host_dc.is_null() {
            ReleaseDC(main, host_dc);
        }
        if !nav_dc.is_null() {
            ReleaseDC(child, nav_dc);
        }
        DeleteObject(region);
        return false;
    }
    // The only WeChat pixels queried are a solid patch to the left of the
    // avatar. Do not use a potentially incorrect host fill as its own oracle.
    let reference = [4, 6, 8].map(|x| GetPixel(nav_dc, px(x), px(38)));
    let nav = reference
        .into_iter()
        .find(|&p| reference.iter().filter(|&&q| close(p, q)).count() >= 2);
    ReleaseDC(child, nav_dc);
    let title = GetPixel(host_dc, dx + px(48), px(14));
    let mut colors = nav.is_some_and(|c| close(c, title));
    let mut geometry = true;
    let mut samples = [0; 3];
    let mut mismatches = [None; 3];
    let mut visible = [[0; 3]; 3];
    for (row, cuts) in visible.iter_mut().enumerate() {
        let k = row as i32 + 1;
        for (edge, cut) in cuts.iter_mut().enumerate() {
            let point = |n| match edge {
                0 => (n, height * k / 4),
                1 => (width - n - 1, height * k / 4),
                _ => (width * k / 4, height - n - 1),
            };
            *cut = (0..=px(26))
                .find(|&n| {
                    let (x, y) = point(n);
                    PtInRegion(region, x, y) != 0
                })
                .unwrap_or(-1);
            // Never accept even one exposed pixel of the client's native
            // border. A mixed-DPI grip can round by one physical pixel.
            geometry &= *cut >= native[edge]
                && (*cut - want[edge]).abs() <= 1
                && (want[edge] != 0 || *cut == 0);
            if *cut <= 0 || *cut > want[edge] + 1 {
                continue;
            }
            // Probe outside the visible region only, using WS_CLIPCHILDREN
            // on the host DC. Never touch the right or bottom of the child DC.
            for n in 0..*cut {
                if n != 0 && n != *cut / 2 && n != *cut - 1 {
                    continue;
                }
                let (x, y) = point(n);
                let color = GetPixel(host_dc, dx + x, y);
                if !nav.is_some_and(|c| close(c, color)) {
                    colors = false;
                    mismatches[edge].get_or_insert((row, n, color));
                }
                samples[edge] += 1;
            }
        }
    }
    ReleaseDC(main, host_dc);
    DeleteObject(region);
    let stable = GetParent(child) == frame
        && GetParent(frame) == main
        && client_box(main) == Some(host)
        && client_box(child) == Some(content)
        && rect_of(frame) == f
        && (IsZoomed(main) != 0) == zoomed;
    let ok = stable && geometry && colors;
    println!("wechat_edges stage={stage} dpi={d} maximized={zoomed} native_lrb={native:?} expected_lrb={want:?} masked_lrb={visible:?} fill_samples_lrb={samples:?} colors_match={colors} stable={stable} ok={ok}");
    if !colors {
        println!("edge_bgr nav={nav:06x?} title={title:06x} first_mismatch_lrb=(row,offset,bgr){mismatches:06x?}");
    }
    ok
}

pub(super) unsafe fn check(app: &App, index: usize, stage: &str) -> bool {
    app.items.get(index).is_some_and(|item| {
        app.selected == index
            && item.c.valid()
            && (item.c.kind != 0 || probe(app.h, item.c.h, stage))
    })
}

#[test]
#[ignore = "passive check of mounted clients, no input or window changes"]
fn mounted_edges() {
    unsafe {
        init();
        let main = FindWindowW(w(CLASS).as_ptr(), null());
        assert!(!main.is_null(), "no running Strata");
        let single_outline = outline(main);
        let owner = pid(main);
        let mut list = (owner, Vec::<(usize, HWND)>::new());
        EnumWindows(Some(collect_hosted), &mut list as *mut _ as _);
        let mut kinds: Vec<_> = list.1.iter().map(|v| v.0).collect();
        kinds.sort_unstable();
        // Keep the full two-account check as the default. Explicitly request
        // a single WeChat only on machines with one logged-in account.
        let expected_wechat = std::env::var("STRATA_EXPECT_WEIXIN")
            .map(|v| v.parse::<usize>().expect("expected WeChat window count"))
            .unwrap_or(2);
        assert!((1..=2).contains(&expected_wechat));
        let mut expected = vec![0; expected_wechat];
        expected.extend([3, 4]);
        assert_eq!(kinds, expected, "expected WeChat, DingTalk and WeCom");
        let clients: Vec<_> = list
            .1
            .into_iter()
            .map(|(kind, child)| (kind, child, pid(child), GetParent(child)))
            .collect();
        let intact = || {
            pid(main) == owner
                && clients.iter().all(|&(_, h, id, frame)| {
                    pid(h) == id && id != 0 && GetParent(h) == frame && pid(frame) == owner
                })
        };
        let seconds = std::env::var("STRATA_EDGE_WATCH_SECONDS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
            .min(300);
        let required = if seconds == 0 { 1 } else { expected_wechat };
        let mut checked = vec![false; clients.len()];
        let start = Instant::now();
        loop {
            assert!(intact(), "mounted clients changed");
            for (i, &(kind, child, _, frame)) in clients.iter().enumerate() {
                if kind == 0 && !checked[i] && GetParent(frame) == main {
                    checked[i] = probe(main, child, "deployed");
                }
            }
            let seen = checked.iter().filter(|&&v| v).count();
            if seen >= required || start.elapsed() >= Duration::from_secs(seconds.max(1)) {
                println!(
                    "mounted={} wechat_edges_verified={seen} required={required}",
                    clients.len()
                );
                assert!(
                    intact() && seen >= required && single_outline,
                    "no passing visible WeChat edge sample for each requested client"
                );
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}
