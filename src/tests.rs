use super::*;
use sha2::{Digest, Sha256};
use std::{
    process::{Child, Command},
    time::Duration,
};
pub(crate) struct Fixture(pub(crate) Child);
unsafe extern "system" fn synthetic_list(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    if m == WM_DRAWITEM && b != 0 {
        let draw = &*(b as *const windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT);
        let d = GetDpiForWindow(h) as i32;
        let fill = |x, y, w_, h_, c| {
            let r = RECT {
                left: x * d / 96,
                top: y * d / 96,
                right: (x + w_) * d / 96,
                bottom: (y + h_) * d / 96,
            };
            let brush = CreateSolidBrush(c);
            FillRect(draw.hDC, &r, brush);
            DeleteObject(brush);
        };
        fill(0, 0, 234, 67, 0xf3f3f3);
        fill(49, 5, 18, 16, 0x3636ff);
        if a == 10 {
            for i in 0..5 {
                for j in 0..3 {
                    if badge::GLYPHS[6][i * 3 + j] == b'1' {
                        fill(55 + 2 * j as i32, 8 + 2 * i as i32, 2, 2, 0xffffff);
                    }
                }
            }
        }
        return 1;
    }
    if m == WM_COMMAND && a >> 16 == BN_CLICKED as usize {
        SetPropW(h, w("FW.Test.Activated").as_ptr(), (a & 65535) as HANDLE);
        return 0;
    }
    DefWindowProcW(h, m, a, b)
}
// Dedicated synthetic rails for the two desktop clients. The assistant
// row has its own dot even at zero messages; it must never be counted.
fn draw_work_rail(mode: isize, kind: usize, fill: impl Fn(i32, i32, i32, i32, u32)) {
    let (center, cy) = if kind == 4 { (132, 112) } else { (119, 120) };
    let rail = if kind == 4 { 152 } else { 140 };
    fill(0, 0, rail, 216, 0xeee9e5);
    fill(rail, 0, 28, 216, 0xcccccc);
    fill(13, 14, 36, 36, 0x1540c6);
    if mode == 1 {
        return;
    }
    let fg = 0x575148;
    if kind == 4 {
        // A filled speech balloon, and an unrelated ring above it.
        for i in -7i32..=7 {
            let dx = (64.0 - (i * i * 64) as f64 / 49.0).sqrt() as i32;
            fill(28 - dx, cy + i, 2 * dx + 1, 1, fg);
        }
        fill(21, 73, 14, 14, fg);
        fill(23, 75, 10, 10, 0xeee9e5);
    } else {
        fill(18, cy - 4, 14, 9, fg);
        fill(21, cy - 6, 8, 13, fg);
    }
    for x in (48..74).step_by(4) {
        fill(x, cy - 5, 2, 11, fg);
    }
    fill(center - 6, 74, 12, 12, 0x3636ff);
    fill(center - 6, 150, 12, 12, 0x3636ff);
    match mode {
        2 => return,
        3 => {
            fill(center - 5, cy - 5, 10, 10, 0x3636ff);
            return;
        }
        _ => {}
    }
    let number = if (101..=200).contains(&mode) {
        mode - 100
    } else {
        6
    } as usize;
    let digits = match number {
        100 => vec![9, 9, 10],
        10..=99 => vec![number / 10, number % 10],
        _ => vec![number],
    };
    let width = 10 + 8 * digits.len() as i32;
    let start = center - width / 2;
    fill(start, cy - 8, width, 16, 0x3636ff);
    for (slot, digit) in digits.into_iter().enumerate() {
        let x = start + 6 + slot as i32 * 8;
        if digit == 10 {
            fill(x, cy - 1, 6, 2, 0xffffff);
            fill(x + 2, cy - 3, 2, 6, 0xffffff);
        } else {
            for j in 0..15 {
                if badge::GLYPHS[digit][j] == b'1' {
                    fill(
                        x + 2 * (j % 3) as i32,
                        cy - 5 + 2 * (j / 3) as i32,
                        2,
                        2,
                        0xffffff,
                    );
                }
            }
        }
    }
}
pub(crate) const CHANGE_BADGE: u32 = WM_APP + 107;
pub(crate) const FOCUS_EDITOR: u32 = WM_APP + 108;
unsafe extern "system" fn paint_badge(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    if matches!(m, WM_NCHITTEST | WM_LBUTTONDOWN | WM_NCLBUTTONDOWN)
        && !GetPropW(h, windows_sys::core::w!("Strata.Fixture.WorkHeader")).is_null()
    {
        if m == WM_NCHITTEST {
            let mut pt = POINT {
                x: b as i16 as i32,
                y: (b >> 16) as i16 as i32,
            };
            ScreenToClient(h, &mut pt);
            let dpi = GetDpiForWindow(h) as i32;
            let (x, y) = (pt.x * 96 / dpi, pt.y * 96 / dpi);
            return if (y < 25 && !(y < 17 && (176..192).contains(&x)))
                || ((25..50).contains(&y) && (470..640).contains(&x))
            {
                HTCAPTION as _
            } else {
                HTCLIENT as _
            };
        }
        let name = if m == WM_LBUTTONDOWN {
            let dpi = GetDpiForWindow(h) as i32;
            let (x, y) = (
                b as i16 as i32 * 96 / dpi,
                (b >> 16) as i16 as i32 * 96 / dpi,
            );
            let flag = match (x, y) {
                (174..=337, 25..=55) => 1,
                (346..=377, 25..=55) => 2,
                (176..=191, 4..=16) => 4,
                (13..=48, 25..=49) => 8,
                (174..=337, 86..=116) => 16,
                _ => 32,
            };
            let seen = windows_sys::core::w!("Strata.Fixture.Seen");
            SetPropW(h, seen, (GetPropW(h, seen) as usize | flag) as _);
            InvalidateRect(h, null(), 0);
            windows_sys::core::w!("Strata.Fixture.Clicks")
        } else {
            windows_sys::core::w!("Strata.Fixture.Drags")
        };
        SetPropW(h, name, (GetPropW(h, name) as usize + 1) as _);
    }
    if m == WM_WINDOWPOSCHANGING && b != 0 && (*(b as *const WINDOWPOS)).flags & SWP_NOSIZE == 0 {
        let delay = RemovePropW(h, windows_sys::core::w!("Strata.Fixture.SlowResize")) as usize;
        if delay != 0 {
            let key = windows_sys::core::w!("Strata.Fixture.InResize");
            SetPropW(h, key, 1usize as HANDLE);
            std::thread::sleep(Duration::from_millis(delay.min(500) as u64));
            SendMessageW(GetAncestor(h, GA_ROOT), WM_NULL, 0, 0);
            RemovePropW(h, key);
        }
    }
    let screen_only = windows_sys::core::w!("Strata.Fixture.ScreenOnly");
    if m == WM_SIZE {
        let key = windows_sys::core::w!("Strata.Fixture.Sizes");
        let sizes = GetPropW(h, key) as usize;
        SetPropW(h, key, (sizes + 1) as HANDLE);
    }
    if m == WM_PAINT
        && !GetPropW(h, screen_only).is_null()
        && MonitorFromWindow(h, MONITOR_DEFAULTTONULL).is_null()
    {
        // Emulate a renderer that stops presenting outside every monitor.
        // Validate rather than ignoring the paint and spinning the UI thread.
        ValidateRect(h, null());
        return 0;
    }
    if m == CHANGE_BADGE {
        if b & 256 != 0 {
            SetPropW(h, screen_only, 1usize as HANDLE);
        } else {
            RemovePropW(h, screen_only);
        }
        SetWindowLongPtrW(h, GWLP_USERDATA, a as _);
        if matches!(b & 15, 3 | 4) {
            SetPropW(h, w("Strata.Fixture.Kind").as_ptr(), (b & 15) as HANDLE);
        }
        if b & 64 != 0 {
            let name = w(if b & 128 == 0 {
                "WeWorkNewTipsWindow"
            } else {
                "Strata.UnrelatedTip"
            });
            let wc = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: GetModuleHandleW(null()),
                lpszClassName: name.as_ptr(),
                ..zeroed()
            };
            RegisterClassW(&wc);
            let popup = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                name.as_ptr(),
                null(),
                WS_POPUP,
                GetSystemMetrics(SM_XVIRTUALSCREEN) - 900,
                0,
                320,
                116,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if popup.is_null() {
                return 0;
            }
            ShowWindow(popup, SW_SHOWNOACTIVATE);
            return 1;
        }
        if b & 16 != 0 {
            windows_sys::Win32::UI::Accessibility::NotifyWinEvent(
                EVENT_OBJECT_VALUECHANGE,
                h,
                OBJID_CLIENT,
                0,
            );
            return 1;
        }
        if b & 32 != 0 {
            return 1;
        }
        InvalidateRect(h, null(), 0);
        // Signal a completed paint, rather than a queued invalidation. The
        // reader observes existing pixels without requesting a client paint.
        UpdateWindow(h);
        GdiFlush();
        return 1;
    }
    if matches!(m, WM_PRINT | WM_PRINTCLIENT | WM_PAINT) {
        if m != WM_PAINT {
            let prop = w("Strata.Fixture.PrintCount");
            let calls = GetPropW(h, prop.as_ptr()) as usize;
            SetPropW(h, prop.as_ptr(), (calls + 1) as HANDLE);
        }
        let mut ps = zeroed();
        let dc = if m == WM_PAINT {
            BeginPaint(h, &mut ps)
        } else {
            a as HDC
        };
        let dpi = GetDpiForWindow(h) as i32;
        let square = |x, y, w_, h_, c| {
            let r = RECT {
                left: x * dpi / 96,
                top: y * dpi / 96,
                right: (x + w_) * dpi / 96,
                bottom: (y + h_) * dpi / 96,
            };
            let brush = CreateSolidBrush(c);
            FillRect(dc, &r, brush);
            DeleteObject(brush);
        };
        // Cover the actual client width even when the monitor is wider
        // than the base 900-DIP test template.
        let mut bounds = zeroed();
        GetClientRect(h, &mut bounds);
        SetDCBrushColor(dc, 0xf3f3f3);
        FillRect(dc, &bounds, GetStockObject(DC_BRUSH) as _);
        square(0, 0, 65, 660, 0xcbcbcb);
        square(13, 14, 36, 36, 0x1540c6);
        let mode = GetWindowLongPtrW(h, GWLP_USERDATA);
        let kind = GetPropW(h, w("Strata.Fixture.Kind").as_ptr()) as usize;
        if m == WM_PAINT {
            let name = w("Strata.Fixture.Draws");
            SetPropW(
                h,
                name.as_ptr(),
                (GetPropW(h, name.as_ptr()) as usize + 1) as HANDLE,
            );
            let r = ps.rcPaint;
            SetPropW(
                h,
                w("Strata.Fixture.Area").as_ptr(),
                ((r.right - r.left) * (r.bottom - r.top)) as HANDLE,
            );
        }
        if matches!(kind, 3 | 4) {
            draw_work_rail(mode, kind, square);
            if !GetPropW(h, windows_sys::core::w!("Strata.Fixture.WorkHeader")).is_null() {
                square(0, 0, 640, 25, 0x99e8cd);
                let seen = GetPropW(h, windows_sys::core::w!("Strata.Fixture.Seen")) as usize;
                let color = |flag: usize| if seen & flag != 0 { 0x2d8839 } else { 0xe78838 };
                square(176, 4, 16, 13, color(4));
                square(470, 25, 170, 25, 0x99e8cd);
                square(174, 25, 164, 31, color(1));
                square(346, 25, 32, 31, color(2));
                square(13, 25, 36, 25, color(8));
                square(174, 86, 164, 31, color(16));
            }
            if m == WM_PAINT {
                EndPaint(h, &ps);
            }
            return 0;
        }
        if mode != 1 {
            square(20, 75, 21, 20, 0xabaf22);
        }
        for (x, y) in [(36, 67), (118, 99)] {
            if x == 36 {
                match mode {
                    1 | 2 => continue,
                    3 => {
                        square(38, 72, 10, 10, 0x3636ff);
                        continue;
                    }
                    101..=200 => {
                        let value = (mode - 100) as usize;
                        let digits = match value {
                            100 => vec![9, 9, 10],
                            10..=99 => vec![value / 10, value % 10],
                            _ => vec![value],
                        };
                        let width = 10 + 8 * digits.len() as i32;
                        let start = 47 - width / 2;
                        square(start, 70, width, 16, 0x3636ff);
                        for (i, digit) in digits.into_iter().enumerate() {
                            let sx = start + 6 + 8 * i as i32;
                            if digit == 10 {
                                square(sx, 77, 6, 2, 0xffffff);
                                square(sx + 2, 75, 2, 6, 0xffffff);
                            } else {
                                for y in 0..5 {
                                    for x in 0..3 {
                                        if badge::GLYPHS[digit][y * 3 + x] == b'1' {
                                            square(
                                                sx + 2 * x as i32,
                                                73 + 2 * y as i32,
                                                2,
                                                2,
                                                0xffffff,
                                            );
                                        }
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    _ => {}
                }
            }
            square(x, y, 18, 16, 0x3636ff);
            for i in 0..5 {
                for j in 0..3 {
                    if badge::GLYPHS[6][i * 3 + j] == b'1' {
                        square(x + 6 + 2 * j as i32, y + 3 + 2 * i as i32, 2, 2, 0xffffff);
                    }
                }
            }
        }
        square(118, 169, 16, 16, 0x2222ff);
        if m == WM_PAINT {
            EndPaint(h, &ps);
        }
        return 0;
    }
    DefWindowProcW(h, m, a, b)
}
pub unsafe fn output_panel(bmp: HBITMAP, path: &std::path::Path) {
    use windows_sys::Win32::Graphics::GdiPlus::*;
    let mut meta: BITMAP = zeroed();
    GetObjectW(bmp, size_of::<BITMAP>() as i32, &mut meta as *mut _ as _);
    let src = CreateCompatibleDC(null_mut());
    let was = SelectObject(src, bmp);
    let (width, height) = if path
        .file_stem()
        .is_some_and(|s| s.to_string_lossy().starts_with("tray-"))
    {
        (meta.bmWidth, meta.bmHeight)
    } else {
        (1160, 770)
    };
    let dst = CreateCompatibleDC(null_mut());
    let reduced = CreateCompatibleBitmap(src, width, height);
    let old = SelectObject(dst, reduced);
    SetStretchBltMode(dst, HALFTONE);
    SetBrushOrgEx(dst, 0, 0, null_mut());
    StretchBlt(
        dst,
        0,
        0,
        width,
        height,
        src,
        0,
        0,
        meta.bmWidth,
        meta.bmHeight,
        SRCCOPY,
    );
    SelectObject(dst, old);
    SelectObject(src, was);
    DeleteDC(dst);
    DeleteDC(src);
    let mut image = null_mut();
    assert_eq!(
        GdipCreateBitmapFromHBITMAP(reduced, null_mut(), &mut image),
        0
    );
    let encoder = windows_sys::core::GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);
    let file = w(&path.to_string_lossy());
    let status = GdipSaveImageToFile(image as _, file.as_ptr(), &encoder, null());
    GdipDisposeImage(image as _);
    DeleteObject(reduced);
    assert_eq!(status, 0);
}
pub(super) unsafe fn test_app() -> App {
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    SetThreadDpiHostingBehavior(DPI_HOSTING_BEHAVIOR_MIXED);
    let h = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        w("STATIC").as_ptr(),
        w("Strata isolated renderer").as_ptr(),
        WS_POPUP | WS_CLIPCHILDREN,
        0,
        0,
        1160,
        770,
        null_mut(),
        null_mut(),
        GetModuleHandleW(null()),
        null(),
    );
    assert!(!h.is_null());
    let mut app = App::new(
        h,
        null_mut(),
        json!({"guard":false,"updates":false}),
        std::env::temp_dir().join(format!("fw-render-test-{}.json", GetCurrentProcessId())),
    );
    let d = GetDpiForWindow(h).max(96) as i32;
    SetWindowPos(
        h,
        null_mut(),
        0,
        0,
        1160 * d / 96,
        770 * d / 96,
        SWP_NOACTIVATE | SWP_NOZORDER,
    );
    app.sync_extra();
    app
}
#[test]
fn badge_patch_matches_full_redraw_in_both_themes() {
    unsafe {
        let mut app = test_app();
        let (_owner, mut c) = spawn(202);
        c.kind = 0;
        app.choose(c);
        assert_eq!(app.items.len(), 1);
        app.items[0].avatar = (0..1600u32)
            .map(|p| 0x445566 + (p % 20) * 0x20202)
            .collect();
        app.extra.badge_probe = Some(Vec::new());
        for (compact, theme) in [(false, 1), (true, 2), (false, 2), (true, 1)] {
            app.cfg["compact"] = json!(compact);
            app.cfg["theme"] = json!(theme);
            app.paint();
            let base = app.extra.badge_probe.clone().unwrap();
            assert!(!base.is_empty() && base.iter().any(|&c| c != base[0]));
            for (count, dot) in [
                (1, false),
                (9, false),
                (10, false),
                (100, false),
                (1, true),
                (0, false),
            ] {
                app.items[0].unread = count;
                app.items[0].watch.unknown = dot;
                app.paint_part(true);
                let patch = app.extra.badge_probe.clone().unwrap();
                app.paint();
                let full = app.extra.badge_probe.as_ref().unwrap();
                let diff = patch.iter().zip(full).filter(|(x, y)| x != y).count();
                assert_eq!(patch.len(), full.len());
                assert_eq!(
                    diff, 0,
                    "count={count}, dot={dot}, compact={compact}, theme={theme}"
                );
                assert_eq!(patch == base, count == 0);
            }
        }
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn four_rounded_corners_restore_the_maximized_outline() {
    unsafe {
        let mut app = test_app();
        let region = CreateRectRgn(0, 0, 0, 0);
        assert!(!region.is_null());
        for size in [(1160, 770), (1660, 1130), (2320, 1540)] {
            let (x, y) = size;
            assert_ne!(
                SetWindowPos(app.h, null_mut(), 0, 0, x, y, SWP_NOACTIVATE | SWP_NOZORDER),
                0
            );
            app.sync_corners();
            assert!(GetWindowRgn(app.h, region) > 1);
            for (a, b) in [(0, 0), (0, y - 1), (x - 1, 0), (x - 1, y - 1)] {
                assert_eq!(PtInRegion(region, a, b), 0);
            }
            for (a, b) in [(x / 2, 0), (x / 2, y - 1), (0, y / 2), (x - 1, y / 2)] {
                assert_ne!(PtInRegion(region, a, b), 0);
            }
        }
        // Only the style on our own invisible test HWND is changed here.
        let flags = GetWindowLongW(app.h, GWL_STYLE);
        SetWindowLongW(app.h, GWL_STYLE, flags | WS_MAXIMIZE as i32);
        assert_ne!(IsZoomed(app.h), 0);
        app.sync_corners();
        assert_eq!(GetWindowRgn(app.h, region), 0);
        SetWindowLongW(app.h, GWL_STYLE, flags);
        app.sync_corners();
        assert!(GetWindowRgn(app.h, region) > 1);
        DeleteObject(region);
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
#[ignore = "save synthetic off-screen UI previews"]
fn render_panels() {
    unsafe {
        let mut app = test_app();
        app.cfg = json!({});
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("previews");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("Strata-256.png"),
            include_bytes!(concat!(env!("OUT_DIR"), "/strata-256.png")),
        )
        .unwrap();
        let shot = |app: &mut App, name: &str| {
            app.extra.preview = Some(dir.join(format!("{name}.png")));
            app.paint();
        };
        app.cfg["theme"] = json!(2);
        shot(&mut app, "home");
        app.cfg["theme"] = json!(1);
        shot(&mut app, "home-light");
        app.cfg["badge"] = json!(true);
        app.cfg["guard"] = json!(true);
        app.cfg["hide"] = json!(true);
        app.cfg["hotkey"] = json!(0x346u32);
        app.page = 2;
        shot(&mut app, "settings-light");
        app.cfg["theme"] = json!(0);
        shot(&mut app, "settings-system");
        app.cfg["theme"] = json!(1);
        app.stage_preference(Action::Auto);
        shot(&mut app, "settings-pending");
        app.extra.pending_settings.clear();
        app.cfg["theme"] = json!(2);
        shot(&mut app, "settings");
        app.extra.tab = 1;
        shot(&mut app, "keys");
        app.extra.tab = 2;
        app.icon = ui::icon();
        shot(&mut app, "about");
        app.cfg["theme"] = json!(1);
        shot(&mut app, "about-light");
        app.cfg["theme"] = json!(2);
        DestroyIcon(app.icon);
        app.icon = null_mut();
        app.page = 3;
        shot(&mut app, "add");
        app.extra.wait = Some((3, std::time::Instant::now() - Duration::from_secs(12)));
        shot(&mut app, "waiting");
        app.extra.wait = None;
        app.extra.retry_launch = Some(3);
        app.status = "请从托盘打开钉钉主窗，再点「重试」".into();
        shot(&mut app, "retry-launch");
        app.extra.retry_launch = None;
        app.status.clear();
        app.page = 1;
        shot(&mut app, "manage");
        app.page = 0;
        app.cfg["theme"] = json!(1);
        app.cfg["compact"] = json!(true);
        shot(&mut app, "compact");
        app.cfg["compact"] = json!(false);
        let (_f, mut a) = spawn(50);
        a.kind = 0;
        let (_g, mut b) = spawn(51);
        b.kind = 3;
        a.name = "微信".into();
        b.name = "钉钉".into();
        app.list = vec![a.clone(), b.clone()];
        shot(&mut app, "candidates");
        app.cfg["theme"] = json!(2);
        shot(&mut app, "candidates-dark");
        app.cfg["theme"] = json!(1);
        app.extra.elevated.insert(a.identity());
        app.extra
            .failed
            .insert(b.identity(), "窗口位置已改变".into());
        app.page = 3;
        shot(&mut app, "retry");
        app.page = 0;
        let original = app.list.clone();
        let kinds = [4, 3, 4, 0, 0, 3, 4];
        for (index, kind) in kinds.into_iter().enumerate() {
            let mut fake = a.clone();
            fake.kind = kind;
            fake.name = APPS[kind].0.into();
            fake.pid = 31000 + index as u32;
            app.list.push(fake);
        }
        app.page = 1;
        shot(&mut app, "management-list");
        app.cfg["theme"] = json!(2);
        shot(&mut app, "management-list-dark");
        app.cfg["theme"] = json!(1);
        app.page = 3;
        shot(&mut app, "add-list");
        app.list = original;
        app.page = 0;
        app.choose(a);
        app.choose(b);
        assert_eq!(app.items.len(), 2, "{}", app.status);
        app.by_slot(0);
        app.by_slot(1);
        app.cfg["notes"] = json!({"0-1":{"name":"工作","mode":1,"color":0,"key":0x34au32},"3-1":{"name":"个人","mode":1,"color":1}});
        app.items[0].unread = 17;
        app.items[1].unread = 1;
        app.items[1].watch.unknown = true;
        app.cfg["compact"] = json!(true);
        shot(&mut app, "account-rail");
        app.cfg["theme"] = json!(2);
        shot(&mut app, "account-rail-dark");
        app.cfg["compact"] = json!(false);
        shot(&mut app, "sidebar-dark");
        app.cfg["theme"] = json!(1);
        shot(&mut app, "sidebar-light");
        let card = |app: &mut App, name: &str, mode: i32, dpi: i32| {
            app.cfg["theme"] = json!(mode);
            app.extra.fly.rows = app.unread_order();
            app.extra.fly.cap = app.extra.fly.rows.len();
            app.extra.fly.dpi = dpi;
            let (width, height) = app.extra.fly.size();
            let dc = GetDC(app.h);
            let mem = CreateCompatibleDC(dc);
            let bmp = CreateCompatibleBitmap(dc, width, height);
            let prev = SelectObject(mem, bmp);
            PatBlt(
                mem,
                0,
                0,
                width,
                height,
                if mode == 2 { BLACKNESS } else { WHITENESS },
            );
            app.paint_fly_dc(mem);
            SelectObject(mem, prev);
            output_panel(bmp, &dir.join(format!("{name}.png")));
            DeleteObject(bmp);
            DeleteDC(mem);
            ReleaseDC(app.h, dc);
        };
        card(&mut app, "tray-dark", 2, 192);
        card(&mut app, "tray-light", 1, 192);
        let notes = app.cfg["notes"].clone();
        app.cfg["notes"]["0-1"] =
            json!({"name":"工作微信","mode":2,"path":dir.join("Strata-256.png")});
        app.items[0].unread = 1;
        app.items[1].unread = 0;
        for (mode, name, dpi) in [
            (2, "tray-single-dark", 192),
            (1, "tray-single", 192),
            (1, "tray-single-100", 96),
            (1, "tray-single-125", 120),
            (1, "tray-single-150", 144),
        ] {
            card(&mut app, name, mode, dpi);
        }
        app.items[0].unread = 127;
        app.items[1].unread = 12;
        app.items[1].watch.unknown = false;
        app.cfg["notes"]["0-1"]["name"] = json!("用于检查过长备注的超长账号名称");
        app.extra.fly.hover = Some(tray::Hit::Later);
        card(&mut app, "tray-counts-long", 1, 192);
        app.cfg["notes"] = notes;
        app.items[0].unread = 17;
        app.items[1].unread = 1;
        app.items[1].watch.unknown = true;
        app.extra.fly = Default::default();
        app.extra.menu = (140, 108);
        app.page = 4;
        app.extra.index = 0;
        shot(&mut app, "account-menu");
        app.page = 5;
        app.extra.note = app.cfg["notes"]["0-1"].clone();
        shot(&mut app, "account-settings");
        app.cfg["theme"] = json!(2);
        shot(&mut app, "account-settings-dark");
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn upgrade_fixture() {
    if std::env::var("FW_TEST_UPGRADE").as_deref() != Ok("1") {
        return;
    }
    let exe = std::env::current_exe().unwrap();
    let parent = exe.parent().unwrap();
    assert_eq!(parent.parent(), Some(std::env::temp_dir().as_path()));
    assert!(parent
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("focus-rust-upgrade-test-"));
    unsafe {
        if let Some(state) = restart::Session::receive().unwrap() {
            assert_eq!(state.targets.len(), 3);
            assert!(!state.backup(&exe).exists());
            let mut app = test_app();
            state.recover(&mut app);
            assert_eq!(app.items.len(), 2, "{}", app.status);
            assert_eq!(app.selected, 1);
            assert_eq!(
                app.items[app.selected].c.h as usize,
                state.targets[1].handle
            );
            for v in &app.items {
                assert_eq!(GetParent(v.c.h), v.frame)
            }
            assert!(app.restore_all());
            app.cleanup();
            DestroyWindow(app.h);
            fs::write(parent.join("verified"), b"handoff complete").unwrap();
            return;
        }
        let requested: Vec<restart::Window> =
            serde_json::from_str(&std::env::var("FW_TEST_TARGETS").unwrap()).unwrap();
        let mut app = test_app();
        for target in &requested[..2] {
            let c = host::recheck(target).unwrap();
            assert!(c.name.starts_with("Strata fixture "));
            app.choose(c);
        }
        let mut state = restart::Session::capture(&app, &exe).unwrap();
        assert_eq!(state.targets, requested[..2]);
        state.targets.push(requested[2].clone());
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
        let next = parent.join("next.exe");
        upgrade::swap(&exe, &next, &state.backup(&exe), || state.launch(&exe)).unwrap();
    }
}
#[test]
fn upgrade_handoff() {
    let dir = std::env::temp_dir().join(format!("focus-rust-upgrade-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let exe = dir.join("Strata.exe");
    let next = dir.join("next.exe");
    let source = std::env::current_exe().unwrap();
    fs::copy(&source, &exe).unwrap();
    fs::copy(&source, &next).unwrap();
    let sha = next.with_extension("exe.sha256");
    let bytes = fs::read(&source).unwrap();
    fs::write(&sha, format!("{:x}  next.exe", Sha256::digest(&bytes))).unwrap();
    assert_eq!(upgrade::read_package(&next).unwrap().len(), bytes.len());
    fs::remove_file(&sha).unwrap();
    assert!(upgrade::read_package(&next).is_err());
    let (_p, a) = unsafe { spawn(91) };
    let (_q, b) = unsafe { spawn(92) };
    let (_r, c) = unsafe { spawn(93) };
    let mut targets: Vec<_> = [&a, &b, &c]
        .iter()
        .enumerate()
        .map(|(i, w)| restart::Window {
            handle: w.h as _,
            pid: w.pid,
            start: w.start,
            kind: w.kind,
            selected: i == 1,
        })
        .collect();
    targets[2].start += 1;
    let result = Command::new(&exe)
        .args(["--exact", "tests::upgrade_fixture"])
        .env("FW_TEST_UPGRADE", "1")
        .env("FW_TEST_TARGETS", serde_json::to_string(&targets).unwrap())
        .status()
        .unwrap();
    assert!(result.success(), "{result:?}");
    let flag = dir.join("verified");
    for _ in 0..160 {
        if fs::read(&flag).is_ok_and(|v| v == b"handoff complete") {
            break;
        }
        std::thread::sleep(Duration::from_millis(75))
    }
    assert_eq!(fs::read(&flag).unwrap(), b"handoff complete");
    assert!(!next.exists());
    unsafe {
        for item in [&a, &b, &c] {
            assert!(item.valid());
            assert!(GetParent(item.h).is_null());
        }
    }
    fs::remove_file(&flag).unwrap();
    for _ in 0..75 {
        if fs::remove_file(&exe).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(40))
    }
    fs::remove_dir(&dir).unwrap()
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[test]
fn fixture() {
    let Ok(tag) = std::env::var("FW_FIXTURE_TAG") else {
        return;
    };
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let bench = std::env::var_os("STRATA_BENCH").is_some();
        if let Ok(mode) = std::env::var("FW_FIXTURE_DPI") {
            let context = match mode.as_str() {
                "pmv1" => DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE,
                "system" => DPI_AWARENESS_CONTEXT_SYSTEM_AWARE,
                "unaware" => DPI_AWARENESS_CONTEXT_UNAWARE,
                _ => panic!("unknown DPI fixture"),
            };
            assert!(!SetThreadDpiAwarenessContext(context).is_null());
        }
        let class = w(if std::env::var_os("FW_FIXTURE_BADGE").is_some() {
            "Strata.SampleBadge"
        } else {
            "STATIC"
        });
        if std::env::var_os("FW_FIXTURE_BADGE").is_some() {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(paint_badge),
                hInstance: GetModuleHandleW(null()),
                lpszClassName: class.as_ptr(),
                ..zeroed()
            };
            RegisterClassW(&wc);
        }
        let h = CreateWindowExW(
            if bench || std::env::var_os("STRATA_FIXTURE_INACTIVE").is_some() {
                WS_EX_NOACTIVATE
            } else {
                WS_EX_APPWINDOW
            },
            class.as_ptr(),
            w(&tag).as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            if bench {
                GetSystemMetrics(SM_XVIRTUALSCREEN) - 3600
            } else {
                100
            },
            120,
            800,
            660,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!h.is_null());
        let d = GetDpiForWindow(h) as i32;
        if std::env::var_os("STRATA_FIXTURE_EDITOR").is_some() {
            let edit = CreateWindowExW(
                WS_EX_CLIENTEDGE,
                w("EDIT").as_ptr(),
                null(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
                96,
                180,
                420,
                48,
                h,
                16usize as _,
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!edit.is_null());
            if std::env::var_os("STRATA_FIXTURE_DIRECT").is_some() {
                // Isolate WM_CHAR/focus from the IME. Applies only to this
                // temporary control, never to the host or a real client.
                windows_sys::Win32::UI::Input::Ime::ImmAssociateContext(edit, null_mut());
            }
        }
        if let Ok(name) = std::env::var("FW_FIXTURE_AVATAR") {
            let btn = CreateWindowExW(
                0,
                w("BUTTON").as_ptr(),
                w(&name).as_ptr(),
                WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON as u32,
                12 * d / 96,
                12 * d / 96,
                36 * d / 96,
                36 * d / 96,
                h,
                7usize as _,
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!btn.is_null());
        }
        if std::env::var_os("FW_FIXTURE_ROWS").is_some() {
            let list_cls = w("FWConversationList");
            let instance = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                hInstance: instance,
                lpszClassName: list_cls.as_ptr(),
                lpfnWndProc: Some(synthetic_list),
                ..zeroed()
            };
            assert_ne!(RegisterClassW(&wc), 0);
            let list = CreateWindowExW(
                0,
                list_cls.as_ptr(),
                null(),
                WS_CHILD | WS_VISIBLE,
                65 * d / 96,
                88 * d / 96,
                250 * d / 96,
                180 * d / 96,
                h,
                null_mut(),
                instance,
                null(),
            );
            assert!(!list.is_null());
            for j in 0..2 {
                let row = CreateWindowExW(
                    0,
                    w("BUTTON").as_ptr(),
                    w("模拟行").as_ptr(),
                    WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32,
                    d / 96,
                    (6 + 70 * j) * d / 96,
                    234 * d / 96,
                    67 * d / 96,
                    list,
                    (10 + j) as usize as _,
                    instance,
                    null(),
                );
                assert_ne!(row, null_mut());
            }
        }
        // A hidden placeholder with a recognisable window class. No screen
        // content is captured or requested in this scenario.
        if std::env::var_os("FW_FIXTURE_CAPTURE").is_some() {
            let class = w("Strata.Test.ScreenshotTool");
            let module = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: module,
                lpszClassName: class.as_ptr(),
                ..zeroed()
            };
            assert_ne!(RegisterClassW(&wc), 0);
            let tool = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                w(&format!("{tag}-capture")).as_ptr(),
                WS_POPUP,
                -32000,
                -32000,
                32,
                32,
                null_mut(),
                null_mut(),
                module,
                null(),
            );
            assert!(!tool.is_null());
        }
        let companions = if std::env::var_os("FW_FIXTURE_COMPANIONS").is_some() {
            let qt = w("Qt51514QWindowToolSaveBits");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: GetModuleHandleW(null()),
                lpszClassName: qt.as_ptr(),
                ..zeroed()
            };
            RegisterClassW(&wc);
            let make = |name: &str, style: u32| {
                let cls = w(if name == "shadow" {
                    "Qt51514QWindowToolSaveBits"
                } else {
                    "STATIC"
                });
                CreateWindowExW(
                    style,
                    cls.as_ptr(),
                    w(&format!("{tag}-{name}")).as_ptr(),
                    WS_POPUP,
                    100,
                    120,
                    800,
                    660,
                    h,
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                )
            };
            let ghost = make(
                "shadow",
                WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE,
            );
            SetLayeredWindowAttributes(ghost, 0, 1, LWA_ALPHA);
            let dialog = make(
                "settings",
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            );
            SetLayeredWindowAttributes(dialog, 0, 1, LWA_ALPHA);
            Some((ghost, dialog))
        } else {
            None
        };
        SetTimer(
            h,
            1,
            if std::env::var_os("STRATA_BENCH").is_some() {
                480000
            } else if std::env::var_os("STRATA_FIXTURE_INACTIVE").is_some() {
                // Allow time for a desktop user to activate the test, then
                // do a cross-process focus/restore cycle.
                115000
            } else {
                25000
            },
            None,
        );
        // FindWindow can see an HWND before WM_CREATE has finished. Signal
        // only after the child controls and the notification surface exist.
        assert_ne!(SetPropW(h, w("FW.FixtureReady").as_ptr(), 1usize as _), 0);
        let mut msg = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0
            && !(msg.message == WM_TIMER && msg.wParam == 1 && msg.hwnd == h)
        {
            if msg.message == FOCUS_EDITOR
                && msg.hwnd == h
                && std::env::var_os("STRATA_FIXTURE_EDITOR").is_some()
            {
                // Use a normal keyboard focus transition followed by a local
                // click. Only the fixture can direct input to its own EDIT.
                let edit = GetDlgItem(h, 16);
                assert!(!edit.is_null() && pid(edit) == GetCurrentProcessId());
                let point = (18 << 16) | 22;
                SetFocus(edit);
                SendMessageW(edit, WM_LBUTTONDOWN, 1, point);
                SendMessageW(edit, WM_LBUTTONUP, 0, point);
                continue;
            }
            if msg.message == WM_APP + 34
                && msg.hwnd == h
                && std::env::var_os("STRATA_FIXTURE_WECOM_TITLE").is_some()
            {
                let root = GetAncestor(h, GA_ROOT);
                let mut r = zeroed();
                assert!(root != h && GetWindowRect(h, &mut r) != 0);
                let title = w("TitleBarWindow");
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(DefWindowProcW),
                    hInstance: GetModuleHandleW(null()),
                    lpszClassName: title.as_ptr(),
                    ..zeroed()
                };
                assert_ne!(RegisterClassW(&wc), 0);
                let popup = CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                    title.as_ptr(),
                    w(&format!("{tag}-title")).as_ptr(),
                    WS_POPUP,
                    r.left,
                    r.top,
                    r.right - r.left + 2,
                    28 * d / 96,
                    root,
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                );
                assert!(!popup.is_null());
                SetLayeredWindowAttributes(popup, 0, 1, LWA_ALPHA);
                ShowWindow(popup, SW_SHOWNOACTIVATE);
                continue;
            }
            if msg.message == WM_APP + 33 {
                if let Some((ghost, dialog)) = companions {
                    ShowWindow(ghost, SW_SHOWNOACTIVATE);
                    ShowWindow(dialog, SW_SHOWNOACTIVATE);
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        DestroyWindow(h);
    }
}
pub(crate) unsafe fn spawn(n: usize) -> (Fixture, Candidate) {
    let name = format!("Strata fixture {} {}", GetCurrentProcessId(), n);
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", "tests::fixture"])
        .env("FW_FIXTURE_TAG", &name);
    if matches!(n, 208 | 211 | 212) {
        cmd.env("STRATA_FIXTURE_EDITOR", "1");
    }
    if n == 211 {
        cmd.env("STRATA_FIXTURE_DIRECT", "1");
    }
    if matches!(n, 208 | 209 | 211) {
        // Never let either independent fixture take the foreground from
        // the host while the cross-process controls are being created.
        cmd.env("STRATA_FIXTURE_INACTIVE", "1");
    }
    if n == 210 {
        cmd.env("STRATA_FIXTURE_WECOM_TITLE", "1");
    }
    if matches!(n, 60..=64) {
        cmd.env("FW_FIXTURE_AVATAR", format!("演示{n}的头像"));
    }
    if matches!(n, 70 | 94 | 123..=125 | 201..=203) {
        cmd.env("FW_FIXTURE_BADGE", "1");
    }
    if matches!(n, 201..=203) {
        cmd.env("STRATA_BENCH", "1");
    }
    if n == 94 {
        cmd.env("FW_FIXTURE_ROWS", "1");
    }
    if n == 90 {
        cmd.env("FW_FIXTURE_COMPANIONS", "1");
    }
    if n == 95 {
        cmd.env("FW_FIXTURE_CAPTURE", "1");
    }
    if let 96..=98 = n {
        cmd.env("FW_FIXTURE_DPI", ["pmv1", "system", "unaware"][n - 96]);
    }
    let p = Fixture(cmd.spawn().unwrap());
    for _ in 0..80 {
        let h = FindWindowW(
            w(if matches!(n, 70 | 94 | 123..=125 | 201..=203) {
                "Strata.SampleBadge"
            } else {
                "STATIC"
            })
            .as_ptr(),
            w(&name).as_ptr(),
        );
        if !h.is_null()
            && pid(h) == p.0.id()
            && IsWindowVisible(h) != 0
            && !GetPropW(h, w("FW.FixtureReady").as_ptr()).is_null()
        {
            let id = p.0.id();
            return (
                p,
                Candidate {
                    h,
                    pid: id,
                    start: detect::process_time(id).unwrap(),
                    name,
                    kind: 5,
                    exe: "test".into(),
                },
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("fixture startup timed out")
}
#[test]
fn cross_process() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (_f, c) = spawn(0);
        let (_g, d) = spawn(1);
        let h = CreateWindowExW(
            0,
            w("STATIC").as_ptr(),
            w("Strata test").as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN,
            100,
            100,
            900,
            720,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!h.is_null());
        let original = GetWindowLongW(c.h, GWL_STYLE);
        let original_ex = GetWindowLongW(c.h, GWL_EXSTYLE);
        let mut before: WINDOWPLACEMENT = zeroed();
        before.length = size_of::<WINDOWPLACEMENT>() as _;
        GetWindowPlacement(c.h, &mut before);
        let mut invalid = c.clone();
        invalid.pid = 0;
        assert!(Hosted::attach(h, invalid).is_err());
        let mut one = Hosted::attach(h, c.clone()).unwrap();
        let mut two = Hosted::attach(h, d.clone()).unwrap();
        let r = RECT {
            left: 100,
            top: 70,
            right: 800,
            bottom: 630,
        };
        one.layout(r, true);
        two.layout(r, false);
        one.activate();
        assert_eq!(GetParent(c.h), one.frame);
        assert_eq!(GetParent(one.frame), h);
        assert_ne!(IsWindowVisible(c.h), 0);
        assert_eq!(IsWindowVisible(d.h), 0);
        one.layout(r, false);
        two.layout(r, true);
        two.activate();
        assert_eq!(IsWindowVisible(c.h), 0);
        assert_ne!(IsWindowVisible(d.h), 0);
        assert!(one.restore());
        assert!(GetParent(c.h).is_null());
        assert_eq!(GetWindowLongW(c.h, GWL_STYLE), original);
        assert_eq!(GetWindowLongW(c.h, GWL_EXSTYLE), original_ex);
        let mut after = before;
        GetWindowPlacement(c.h, &mut after);
        let a = before.rcNormalPosition;
        let b = after.rcNormalPosition;
        assert_eq!(
            (a.left, a.top, a.right, a.bottom),
            (b.left, b.top, b.right, b.bottom)
        );
        drop(two);
        assert!(GetParent(d.h).is_null());
        assert_ne!(IsWindowVisible(d.h), 0);
        DestroyWindow(h);
    }
}

#[test]
fn account_workflow() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetThreadDpiHostingBehavior(DPI_HOSTING_BEHAVIOR_MIXED);
        let (_one, a) = spawn(2);
        let (_two, b) = spawn(3);
        let h = CreateWindowExW(
            0,
            w("STATIC").as_ptr(),
            w("Strata controlled test").as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_VISIBLE,
            50,
            50,
            1160,
            770,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!h.is_null());
        let temp = std::env::temp_dir().join(format!("fw-test-{}.json", GetCurrentProcessId()));
        let mut app = App {
            h,
            extra: Extra::default(),
            items: vec![],
            list: vec![],
            selected: 0,
            page: 0,
            offset: 0,
            all: false,
            cfg: json!({"guard":false}),
            path: temp.clone(),
            status: String::new(),
            hits: vec![],
            hover: None,
            scroll: 0,
            tray: false,
            icon: null_mut(),
        };
        app.choose(a.clone());
        app.choose(b.clone());
        app.layout(true);
        assert_eq!(app.items.len(), 2, "{}", app.status);
        app.items[0].unread = 3;
        app.action(Action::Filter);
        app.paint();
        assert!(app.hits.iter().any(|(_, a)| *a == Action::Select(0)));
        assert!(!app.hits.iter().any(|(_, a)| *a == Action::Select(1)));
        app.action(Action::Select(0));
        assert!(!app.extra.filter);
        assert_eq!(app.selected, 0);
        app.action(Action::Menu(0));
        app.paint();
        app.action(Action::Edit(0));
        app.paint();
        assert!(!app.extra.surface.sheet.is_null() && !app.extra.surface.shade.is_null());
        assert_eq!(GetParent(app.items[app.selected].frame), app.h);
        let mut mouse: MSG = zeroed();
        mouse.message = WM_LBUTTONUP;
        mouse.hwnd = app.extra.surface.sheet;
        mouse.lParam = 5 | (5 << 16);
        app.extra.surface.input(app.h, &mut mouse);
        assert_eq!(mouse.hwnd, app.h);
        let (x, y, _, _) = app.panel_box();
        assert_eq!(mouse.lParam as i16 as i32, 5 + x * app.dpi() / 96);
        assert_eq!((mouse.lParam >> 16) as i16 as i32, 5 + y * app.dpi() / 96);
        assert_ne!(
            SetWindowTextW(app.extra.edit, w("工作账号").as_ptr()),
            0,
            "编辑框未建立: {}",
            GetLastError()
        );
        app.action(Action::Color(2));
        // Reserve a free Ctrl+Alt+Shift+Fx under a different id first.  This
        // makes conflict/rollback deterministic even on a machine with global
        // shortcuts already installed by the user.
        let mods = MOD_CONTROL | MOD_ALT | MOD_SHIFT;
        let vk = (0x7c..=0x87)
            .rev()
            .find(|vk| RegisterHotKey(h, 900, mods, *vk) != 0)
            .expect("no free test combination");
        let key = mods * 256 + vk;
        app.record_key(key);
        assert!(app.extra.bindings.0.is_empty());
        app.action(Action::SaveNote);
        assert_eq!(app.page, 5);
        assert!(app.status.contains("1409"), "{}", app.status);
        assert!(app.cfg["notes"].is_null());
        assert!(app.extra.bindings.0.is_empty());
        assert_ne!(UnregisterHotKey(h, 900), 0);
        app.action(Action::SaveNote);
        assert_eq!(
            app.page,
            0,
            "保存被拒绝，{}，Win32 {}",
            app.status,
            GetLastError()
        );
        assert_eq!(app.account(0), "工作账号");
        assert!(app.extra.surface.sheet.is_null() && app.extra.surface.shade.is_null());
        assert_eq!(app.account_shortcut(0), key);
        assert!(!app.bind("", key));
        assert!(!app.bind(&app.extra.keys[1].clone(), key));
        app.action(Action::Edit(0));
        app.action(Action::DefaultNote);
        assert_eq!(shortcuts::code(&app.extra.note["key"]), key);
        app.record_key(0);
        app.action(Action::Back);
        assert_eq!(app.account_shortcut(0), key);
        app.action(Action::Select(1));
        app.summon((0x1000 + key) as usize);
        assert_eq!(app.selected, 0);
        app.action(Action::Pin(1));
        assert_eq!(app.selected, 1);
        assert_eq!(app.account(1), "工作账号");
        app.paint();
        assert!(app.nav_key(VK_UP as u32));
        assert!(app.extra.focus == Some(Action::Select(0)));
        assert_eq!(app.selected, 1);
        assert!(app.nav_key(VK_ESCAPE as u32));
        app.paint();
        let point = |slot: i32| POINT {
            x: 50,
            y: 98 + slot * 68,
        };
        app.drag_message(WM_LBUTTONDOWN, Some(Action::Select(0)), point(0));
        app.drag_message(WM_MOUSEMOVE, Some(Action::Select(1)), point(1));
        app.drag_message(WM_LBUTTONUP, Some(Action::Select(1)), point(1));
        assert_eq!(app.selected, 0);
        assert_eq!(app.items[0].c.h, a.h);
        assert_eq!(app.account_shortcut(0), key);
        app.items[0].unread = 3;
        app.items[1].unread = 18;
        assert_eq!(app.unread_order(), [1, 0]);
        app.items[1].unread = 3;
        assert_eq!(app.unread_order(), [0, 1]);
        app.items[1].unread = 101;
        assert_eq!(app.amount(1), "99+");
        app.items[1].watch.unknown = true;
        assert_eq!(app.amount(1), "新消息");
        app.action(Action::Pin(1));
        app.action(Action::Manage);
        app.paint();
        app.action(Action::Detach(0));
        assert!(GetParent(b.h).is_null());
        assert!(app.restore_all());
        assert!(GetParent(a.h).is_null());
        assert!(app.extra.bindings.0.is_empty());
        assert_ne!(RegisterHotKey(h, 900, mods, vk), 0);
        UnregisterHotKey(h, 900);
        app.cleanup();
        DestroyWindow(h);
        let _ = fs::remove_file(temp);
    }
}

#[test]
fn park_switch_restore() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetThreadDpiHostingBehavior(DPI_HOSTING_BEHAVIOR_MIXED);
        let (_fx, mut c) = spawn(4);
        c.kind = 3;
        let host = CreateWindowExW(
            0,
            w("STATIC").as_ptr(),
            w("Strata test container").as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN,
            80,
            80,
            1080,
            710,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        let mut bad = c.clone();
        bad.start = bad.start.wrapping_add(1);
        assert!(Hosted::attach(host, bad).is_err());
        let mut v = Hosted::attach(host, c.clone()).unwrap();
        let size = RECT {
            left: 216,
            top: 0,
            right: 1060,
            bottom: 690,
        };
        let mut parking = null_mut();
        for _ in 0..5 {
            v.layout(size, false);
            parking = GetParent(v.frame);
            assert!(!parking.is_null() && parking != host);
            let mut p: RECT = zeroed();
            GetWindowRect(parking, &mut p);
            assert!(p.right <= GetSystemMetrics(SM_XVIRTUALSCREEN));
            assert_eq!(GetParent(c.h), v.frame);
            assert_ne!(IsWindowVisible(c.h), 0);
            v.layout(size, true);
            assert_eq!(GetParent(v.frame), host);
            assert_eq!(IsWindowVisible(parking), 0);
            let region = CreateRectRgn(0, 0, 1, 1);
            assert_ne!(GetWindowRgn(v.frame, region), 0);
            assert_ne!(PtInRegion(region, 150, 120), 0);
            assert_eq!(PtInRegion(region, 824, 10), 0);
            DeleteObject(region);
            // A stale frame can still contain a perfectly aligned child.
            // Repeating the same layout must verify the OS rectangle too.
            assert_ne!(
                SetWindowPos(
                    v.frame,
                    null_mut(),
                    432,
                    0,
                    1270,
                    890,
                    SWP_NOZORDER | SWP_NOACTIVATE
                ),
                0
            );
            v.layout(size, true);
            let mut expected = POINT {
                x: size.left,
                y: size.top,
            };
            assert_ne!(ClientToScreen(host, &mut expected), 0);
            let mut fixed: RECT = zeroed();
            assert_ne!(GetWindowRect(v.frame, &mut fixed), 0);
            assert_eq!((fixed.left, fixed.top), (expected.x, expected.y));
            assert_eq!(
                (fixed.right - fixed.left, fixed.bottom - fixed.top),
                (844, 690)
            );
        }
        ShowWindow(host, SW_HIDE);
        v.layout(size, true);
        assert_eq!(GetParent(v.frame), parking);
        assert!(v.restore());
        assert_eq!(IsWindow(parking), 0);
        assert!(GetParent(c.h).is_null());
        DestroyWindow(host);
    }
}

#[test]
fn uia_on_owned_fixture() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (_f, a) = spawn(60);
        let mut profile = None;
        for _ in 0..5 {
            profile = access::profile(a.h, a.pid, 0);
            if profile.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(90));
        }
        let p = profile.expect("avatar was unavailable");
        assert_eq!(Some(p.id), access::id_for(0, "演示60"));
        assert!(p.region.is_some());
        assert_eq!(access::profile(a.h, 0, 0), None);
        assert_eq!(access::profile(a.h, a.pid, 4), None);
    }
}

#[test]
fn clipped_client_dc_in_another_process() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (_f, c) = spawn(70);
        // The synthetic HWND may become visible before its first paint
        // completes. Publish mode 0 (six messages) and flush its GDI batch
        // before exercising the passive reader. Never redraw a real client.
        assert_eq!(pid(c.h), _f.0.id());
        assert_eq!(SendMessageW(c.h, CHANGE_BADGE, 0, 0), 1);
        for avatar in [true, false] {
            let obs = badge::read(
                c.h,
                0,
                Some([13, 14, 49, 50]),
                avatar,
                Default::default(),
                true,
            )
            .expect("client rendering");
            assert_eq!(obs.count, Some(6), "avatar={avatar}");
            assert_eq!(obs.avatar.len(), if avatar { 1600 } else { 0 });
        }
        let photo_only = badge::read(
            c.h,
            0,
            Some([13, 14, 49, 50]),
            true,
            Default::default(),
            false,
        )
        .unwrap();
        assert_eq!(photo_only.avatar.len(), 1600);
        assert!(photo_only.count.is_none());
        assert!(badge::read(c.h, 0, None, false, Default::default(), false).is_none());
        assert!(badge::row_number(c.h, [66, 94, 300, 164]));
        assert!(!badge::row_number(c.h, [66, 164, 300, 234]));
    }
}

#[test]
fn late_peer_releases_inherited_slot_without_binding_it_permanently() {
    unsafe {
        let mut app = test_app();
        let (_a, mut a) = spawn(75);
        let (_b, mut b) = spawn(76);
        a.kind = 0;
        b.kind = 0;
        let original = json!({"0-1":{"name":"顺序备注","mode":1,"color":1}});
        app.cfg["notes"] = original.clone();
        app.choose(a.clone());
        app.by_slot(0);
        let profile = access::PublicProfile {
            id: access::id_for(0, "新账号").unwrap(),
            region: None,
        };
        app.resolve(0, profile);
        assert_eq!(app.account(0), "顺序备注");
        assert_eq!(app.cfg["notes"], original);
        app.choose(b);
        app.by_slot(0);
        let label = app.account(0);
        assert_ne!(label, "顺序备注");
        assert_eq!(app.cfg["notes"], original);
        assert!(app.restore_all());
        app.choose(a);
        app.by_slot(0);
        assert_eq!(app.account(0), "顺序备注");
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
        let _ = fs::remove_file(&app.path);
    }
}

#[test]
fn ambiguous_legacy_notes_never_move_to_another_profile() {
    unsafe {
        let mut app = test_app();
        let (_a, mut a) = spawn(71);
        let (_b, mut b) = spawn(72);
        a.kind = 0;
        b.kind = 0;
        app.cfg["notes"] = json!({"0-1":{"name":"原有备注","mode":1,"color":2,"key":0x77du32}});
        let initial = app.cfg["notes"].clone();
        app.choose(a);
        app.choose(b);
        app.by_slot(0);
        let early = (app.account(0), app.account_shortcut(0));
        let id = access::id_for(0, "另一个演示账号").unwrap();
        app.resolve(
            0,
            access::PublicProfile {
                id: id.clone(),
                region: None,
            },
        );
        app.apply_order();
        let untouched = app.cfg["notes"] == initial && !app.extra.bindings.0.contains_key(&id);
        let label = app.account(0);
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
        let _ = fs::remove_file(&app.path);
        assert_ne!(early.0, "原有备注");
        assert_eq!(early.1, 0);
        assert!(untouched);
        assert_ne!(label, "原有备注");
    }
}

#[test]
fn ambiguous_duplicate_name_does_not_assign_an_arbitrary_shortcut() {
    unsafe {
        let mut app = test_app();
        let (_a, mut a) = spawn(73);
        let (_b, mut b) = spawn(74);
        a.kind = 0;
        b.kind = 0;
        let id = access::id_for(0, "同名演示账号").unwrap();
        let profile = access::PublicProfile {
            id: id.clone(),
            region: None,
        };
        app.cfg["notes"][&id] = json!({"name":"原有备注","key":0x77du32});
        app.choose(a);
        app.choose(b);
        app.resolve(0, profile.clone());
        app.resolve(1, profile);
        app.apply_order();
        let independent = app.extra.keys[0] != app.extra.keys[1]
            && (0..2).all(|i| app.account(i) != "原有备注" && app.account_shortcut(i) == 0)
            && !app.extra.bindings.0.contains_key(&id);
        let preserved = app.cfg["notes"][&id]["name"] == "原有备注";
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
        let _ = fs::remove_file(&app.path);
        assert!(
            preserved && independent,
            "both names must be treated as ambiguous"
        );
    }
}

#[test]
fn order_and_keys_after_reopen() {
    unsafe {
        let mut app = test_app();
        let (_a, mut a) = spawn(61);
        let (_b, mut b) = spawn(62);
        a.kind = 0;
        b.kind = 0;
        let first = access::id_for(0, "演示61").unwrap();
        let second = access::id_for(0, "演示62").unwrap();
        let profile = |id: &str| access::PublicProfile {
            id: id.into(),
            region: None,
        };
        let mods = MOD_ALT | MOD_SHIFT | MOD_CONTROL;
        let vk = (0x7c..=0x87)
            .rev()
            .find(|k| RegisterHotKey(app.h, 700, mods, *k) != 0)
            .unwrap();
        UnregisterHotKey(app.h, 700);
        let key = mods * 256 + vk;
        app.choose(a.clone());
        app.choose(b.clone());
        app.reorder(1, 0);
        app.action(Action::Edit(1));
        SetWindowTextW(
            app.extra.edit,
            w("一二三四五六七八九十一二三四五六七八").as_ptr(),
        );
        app.record_key(key);
        app.action(Action::SaveNote);
        assert_eq!(app.page, 5);
        assert!(app.status.contains("过长"));
        assert!(app.extra.bindings.0.is_empty());
        SetWindowTextW(app.extra.edit, w("独立账号 A").as_ptr());
        app.action(Action::SaveNote);
        assert_eq!(app.page, 0);
        app.resolve(1, profile(&first));
        app.resolve(0, profile(&second));
        app.apply_order();
        assert_eq!(app.cfg["order"], json!([second, first]));
        assert_eq!(app.account_shortcut(1), key);
        // Naming the first client frees 1 without renumbering the live second client.
        assert_eq!(app.account(0), "微信 2");
        assert_eq!(app.account(1), "独立账号 A");
        assert!(app.restore_all());
        assert!(app.extra.bindings.0.is_empty());
        let cfg = fs::read_to_string(&app.path).unwrap();
        assert!(!cfg.contains("演示61") && !cfg.contains("演示62") && !cfg.contains("~0:"));
        app.cfg = serde_json::from_str(&cfg).unwrap();
        app.choose(b.clone());
        app.choose(a.clone());
        app.resolve(0, profile(&second));
        app.resolve(1, profile(&first));
        app.apply_order();
        assert_eq!(app.items[0].c.h, b.h);
        assert_eq!(app.items[1].c.h, a.h);
        assert_eq!(app.account_shortcut(1), key);
        assert_eq!(app.extra.bindings.0.get(&first), Some(&key));
        app.items[1].unread = 6;
        app.action(Action::Select(0));
        app.summon((0x1000 + key) as usize);
        assert_eq!(app.selected, 1);
        assert_eq!(app.items[1].unread, 6);
        app.detach(1);
        assert!(!app.extra.bindings.0.contains_key(&first));
        app.choose(a.clone());
        let i = app.items.iter().position(|h| h.c.h == a.h).unwrap();
        app.resolve(i, profile(&second));
        assert_ne!(app.extra.keys[0], app.extra.keys[1]);
        assert_eq!(app.account_shortcut(i), 0);
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
        let _ = fs::remove_file(&app.path);
    }
}

#[test]
fn restore_minimized_and_zoomed() {
    unsafe {
        let mut app = test_app();
        for (tag, show) in [(81, SW_SHOWMINNOACTIVE), (82, SW_MAXIMIZE)] {
            let (_f, c) = spawn(tag);
            ShowWindow(c.h, show);
            let mut wp: WINDOWPLACEMENT = zeroed();
            wp.length = size_of::<WINDOWPLACEMENT>() as _;
            assert_ne!(GetWindowPlacement(c.h, &mut wp), 0);
            let before = (
                IsIconic(c.h),
                IsZoomed(c.h),
                GetWindowLongW(c.h, GWL_EXSTYLE),
            );
            let mut item = Hosted::attach(app.h, c.clone()).unwrap();
            assert_eq!((IsIconic(c.h), IsZoomed(c.h)), (0, 0));
            assert!(item.restore());
            assert!(GetParent(c.h).is_null());
            let mut after = wp;
            assert_ne!(GetWindowPlacement(c.h, &mut after), 0);
            assert_eq!(
                (
                    IsIconic(c.h),
                    IsZoomed(c.h),
                    GetWindowLongW(c.h, GWL_EXSTYLE)
                ),
                before
            );
            let a = wp.rcNormalPosition;
            let b = after.rcNormalPosition;
            assert_eq!(
                (a.left, a.top, a.right, a.bottom),
                (b.left, b.top, b.right, b.bottom)
            );
        }
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn unread_changes_follow_the_correct_parked_window() {
    unsafe {
        let mut app = test_app();
        let mut owned = vec![];
        ShowWindow(app.h, SW_SHOWNOACTIVATE);
        for (i, k) in [0, 3, 4].into_iter().enumerate() {
            let (proc, mut c) = spawn(123 + i);
            owned.push(proc);
            c.kind = k;
            app.choose(c);
            assert_eq!(app.items.len(), i + 1, "{}", app.status);
            app.items[i].watch.check_badges_only();
            let key = app.extra.keys[i].clone();
            app.cfg["notes"][key]["mode"] = json!(1);
        }
        app.layout(false);
        // Only address the test process that owns the fixture, never a
        // native client. Mode 0 = 6, 1 = blank rail, 2 = read, 3 = dot.
        let update = |app: &mut App, modes: [usize; 3]| {
            let mut previous = [0; 3];
            for (i, v) in app.items.iter_mut().enumerate() {
                assert_eq!(pid(v.c.h), owned[i].0.id());
                assert_eq!(SendMessageW(v.c.h, CHANGE_BADGE, modes[i], 0), 1);
                v.watch.check_badges_only();
                previous[i] = v.watch.issued_observations();
            }
            let start = std::time::Instant::now();
            loop {
                app.poll_clients();
                if app.items.iter().enumerate().all(|(i, v)| {
                    v.watch.samples.len() > previous[i]
                        && (modes[i] == 1
                            // A monitor change requires two independent zero
                            // readings. Wait for recognition, not just a raw
                            // sample, with the same 500 ms failure bound.
                            || (v.watch.samples.last().is_some_and(|s| s.0.is_some())
                                && (modes[i] != 2 || (v.unread == 0 && v.watch.reliable())))
                            || start.elapsed() >= Duration::from_millis(500))
                }) {
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(6),
                    "no observer response"
                );
                let mut msg = zeroed();
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(12));
            }
        };
        update(&mut app, [0, 2, 3]);
        assert_eq!(app.unread_order(), vec![0, 2]);
        assert_eq!(app.amount(0), "6");
        assert_eq!(app.amount(2), "新消息");
        app.action(Action::Select(0));
        update(&mut app, [3, 0, 2]);
        assert_eq!(
            app.unread_order(),
            vec![1, 0],
            "samples={:?}",
            app.items
                .iter()
                .map(|v| &v.watch.samples)
                .collect::<Vec<_>>()
        );
        assert_eq!(app.amount(0), "新消息");
        assert_eq!(app.amount(1), "6");
        ShowWindow(app.h, SW_HIDE);
        app.layout(false);
        for _ in 0..3 {
            update(&mut app, [2, 1, 2]);
        }
        assert_eq!(
            app.unread_order(),
            vec![1],
            "samples={:?} stale={:?}",
            app.items[1].watch.samples,
            app.items[1].watch.stale
        );
        app.items[1].watch.age_blank();
        update(&mut app, [2, 1, 2]);
        assert!(app.unread_order().is_empty());
        assert_eq!(app.items[1].watch.stale, Some((6, false)));
        ShowWindow(app.h, SW_SHOWNOACTIVATE);
        app.action(Action::Select(1));
        update(&mut app, [2, 2, 0]);
        assert_eq!(app.unread_order(), vec![2]);
        assert!(app.items[1].watch.stale.is_none());
        app.action(Action::Detach(2));
        assert_eq!(app.items.len(), 2);
        assert!(app.unread_order().is_empty());
        // Two independent Weixin-style windows, including a parked one.
        app.items[1].c.kind = 0;
        for (n, (a, b)) in [
            (2, 200),
            (101, 110),
            (102, 109),
            (2, 102),
            (109, 101),
            (110, 2),
            (200, 3),
            (1, 101),
            (2, 2),
        ]
        .into_iter()
        .enumerate()
        {
            app.action(Action::Select(n % 2));
            update(&mut app, [a, b, 2]);
            for (i, mode) in [a, b].into_iter().enumerate() {
                if mode != 1 {
                    assert!(
                        app.items[i].watch.samples.last().unwrap().0.is_some(),
                        "no readable frame in 500 ms step={n} account={i}, raw={mode}"
                    );
                }
                let expected = match mode {
                    1 | 200 => "99+".into(),
                    2 => "0".into(),
                    3 => "新消息".into(),
                    _ => (mode - 100).to_string(),
                };
                assert_eq!(
                    app.amount(i),
                    expected,
                    "step={n}, account={i}, fixture={mode}, raw_state={}, samples={:?}, parent_ok={}, enabled={}",
                    GetWindowLongPtrW(app.items[i].c.h,GWLP_USERDATA),
                    app.items[i].watch.samples, GetParent(app.items[i].c.h)==app.items[i].frame,IsWindowEnabled(app.items[i].c.h)
                );
            }
        }
        assert!(app.unread_order().is_empty());
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn picker_refresh_and_changed_client_are_safe() {
    unsafe {
        let mut app = test_app();
        let (_p, a) = spawn(121);
        let (_q, b) = spawn(122);
        app.page = 3;
        app.refresh_candidates(vec![a.clone(), b.clone()]);
        let choice = Some(Action::Attach(0));
        app.hover = choice;
        app.extra.focus = choice;
        app.refresh_candidates(vec![b.clone(), a.clone()]);
        assert_eq!(app.list[0].identity(), a.identity());
        assert!(app.hover == choice && app.extra.focus == choice);
        let style = GetWindowLongW(a.h, GWL_STYLE);
        let ex = GetWindowLongW(a.h, GWL_EXSTYLE);
        ShowWindow(a.h, SW_HIDE);
        assert!(Hosted::attach(app.h, a.clone()).is_err());
        assert_eq!(IsWindowVisible(a.h), 0);
        assert_eq!(
            GetWindowLongW(a.h, GWL_STYLE) as u32,
            style as u32 & !WS_VISIBLE
        );
        assert_eq!(GetWindowLongW(a.h, GWL_EXSTYLE), ex);
        assert!(GetParent(a.h).is_null());
        app.refresh_candidates(vec![b.clone()]);
        assert!(app.hover.is_none() && app.extra.focus.is_none());
        assert_eq!(app.list[0].identity(), b.identity());
        ShowWindow(a.h, SW_SHOWNOACTIVATE);
        let mut changed = a.clone();
        changed.kind = 0;
        changed.exe = "Weixin.exe".into();
        assert!(Hosted::attach(app.h, changed).is_err());
        app.refresh_candidates(vec![a.clone(), b.clone()]);
        assert_eq!(app.list[0].identity(), b.identity());
        let mut host = Hosted::attach(app.h, a.clone()).unwrap();
        assert!(host.restore());
        assert!(GetParent(a.h).is_null());
        assert_ne!(IsWindowVisible(a.h), 0);
        app.cleanup();
        DestroyWindow(app.h);
    }
}
#[test]
fn wechat_capture_hides_then_restores_same_client() {
    unsafe {
        let mut app = test_app();
        let (_f, mut c) = spawn(95);
        c.kind = 0;
        let name = w(&format!("{}-capture", c.name));
        let mut tool = null_mut();
        for _ in 0..100 {
            tool = FindWindowW(w("Strata.Test.ScreenshotTool").as_ptr(), name.as_ptr());
            if !tool.is_null() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!tool.is_null() && pid(tool) == c.pid);
        app.choose(c.clone());
        ShowWindow(app.h, SW_SHOWNOACTIVATE);
        app.layout(false);
        let parent = app.items[0].frame;
        app.watch_presence();
        ShowWindow(c.h, SW_HIDE);
        app.watch_presence();
        assert!(app.extra.presence.hidden.is_none());
        assert_ne!(IsWindowVisible(app.h), 0);
        ShowWindow(tool, SW_SHOWNOACTIVATE);
        app.watch_presence();
        assert_eq!(IsWindowVisible(app.h), 0);
        assert_eq!(app.extra.presence.hidden.unwrap().0, c.h as usize);
        app.layout(false);
        app.watch_presence();
        assert_eq!(GetParent(c.h), parent);
        assert_eq!(IsWindowVisible(app.h), 0);
        ShowWindow(tool, SW_HIDE);
        ShowWindow(c.h, SW_SHOWNOACTIVATE);
        app.watch_presence();
        assert!(app.extra.presence.hidden.is_none());
        assert_eq!(GetParent(c.h), parent);
        assert_ne!(IsWindowVisible(c.h), 0);
        assert_ne!(IsWindowVisible(app.h), 0);
        assert!(app.restore_all());
        assert!(GetParent(c.h).is_null());
        app.cleanup();
        DestroyWindow(app.h);
        let _ = fs::remove_file(app.path);
    }
}

#[test]
fn sizing_grips_reach_the_host_without_changing_child_bounds() {
    unsafe {
        let mut app = test_app();
        ShowWindow(app.h, SW_SHOWNOACTIVATE);
        let (_worker, mut candidate) = spawn(201);
        candidate.kind = 4;
        let mut v = Hosted::attach(app.h, candidate).unwrap();
        let r = RECT {
            left: 216,
            top: 0,
            right: 1160,
            bottom: 770,
        };
        v.layout(r, true);
        let mask = CreateRectRgn(0, 0, 0, 0);
        assert!(GetWindowRgn(v.frame, mask) > 1);
        let mut size: RECT = zeroed();
        GetClientRect(v.frame, &mut size);
        assert_eq!((size.right, size.bottom), (944, 770));
        // The top grip is now a narrow resize edge. The former y=13
        // check fell inside WeCom's actual interactive header.
        for (x, y) in [(942, 385), (472, 768), (472, 1), (56, 1)] {
            assert_eq!(PtInRegion(mask, x, y), 0, "blocked: {x} {y}");
        }
        for x in [56, 472] {
            assert_ne!(PtInRegion(mask, x, 13), 0, "native header covered at x={x}");
        }
        assert_ne!(PtInRegion(mask, 472, 385), 0);
        DeleteObject(mask);
        assert!(v.restore());
        app.cleanup();
        DestroyWindow(app.h);
    }
}
#[test]
fn cold_parked_weixin_uses_the_hosts_monitor_before_first_activation() {
    unsafe {
        let app = test_app();
        ShowWindow(app.h, SW_SHOWNOACTIVATE);
        let (_fixture, mut c) = spawn(96);
        c.kind = 0;
        let mut client = Hosted::attach(app.h, c.clone()).expect("Weixin frame");
        let rect = RECT {
            left: 216,
            top: 0,
            right: 1100,
            bottom: 700,
        };
        for visible in [false, true, false] {
            client.layout(rect, visible);
            if !visible {
                let parked = GetParent(client.frame);
                assert!(host::invisible_park(parked));
                assert_ne!(GetForegroundWindow(), parked);
                assert_eq!(
                    MonitorFromWindow(parked, MONITOR_DEFAULTTONULL),
                    MonitorFromWindow(app.h, MONITOR_DEFAULTTONEAREST)
                );
                assert_eq!(GetDpiForWindow(parked), GetDpiForWindow(app.h));
                assert_eq!(GetDpiForWindow(c.h), GetDpiForWindow(app.h));
            }
        }
        assert!(client.restore());
        assert!(GetParent(c.h).is_null());
        let mut app = app;
        app.cleanup();
        DestroyWindow(app.h);
        let _ = fs::remove_file(app.path);
    }
}

#[test]
fn mixed_dpi_frames_survive_parking_and_restore() {
    unsafe {
        let mut app = test_app();
        ShowWindow(app.h, SW_SHOWNOACTIVATE);
        for (tag, context) in [
            (96, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE),
            (97, DPI_AWARENESS_CONTEXT_SYSTEM_AWARE),
            (98, DPI_AWARENESS_CONTEXT_UNAWARE),
        ] {
            let (_f, mut c) = spawn(tag);
            c.kind = 3;
            let check = |h| {
                assert_ne!(
                    AreDpiAwarenessContextsEqual(context, GetWindowDpiAwarenessContext(h)),
                    0,
                    "DPI context changed for {tag}"
                )
            };
            check(c.h);
            let style = GetWindowLongW(c.h, GWL_STYLE);
            let parent_context = GetThreadDpiAwarenessContext();
            let mut client = Hosted::attach(app.h, c.clone()).expect("DPI-aware child host");
            let size = RECT {
                left: 216,
                top: 0,
                right: 1160,
                bottom: 770,
            };
            for on in [true, false, true] {
                client.layout(size, on);
                assert_eq!(GetParent(c.h), client.frame);
                assert_eq!(GetParent(client.frame) == app.h, on);
                check(client.frame);
                check(c.h);
                assert_ne!(
                    AreDpiAwarenessContextsEqual(parent_context, GetThreadDpiAwarenessContext()),
                    0
                );
            }
            assert!(client.restore());
            check(c.h);
            assert!(GetParent(c.h).is_null());
            assert_eq!(GetWindowLongW(c.h, GWL_STYLE), style);
        }
        app.cleanup();
        DestroyWindow(app.h);
        let _ = fs::remove_file(app.path);
    }
}

#[test]
fn prune_closed_client_and_end_capture() {
    unsafe {
        let mut app = test_app();
        let (f, mut a) = spawn(83);
        let (_g, mut b) = spawn(84);
        a.kind = 0;
        b.kind = 3;
        app.choose(a.clone());
        app.choose(b.clone());
        app.items[0].unread = 12;
        app.extra.presence.hidden = Some((a.h as usize, std::time::Instant::now()));
        ShowWindow(a.h, SW_HIDE);
        assert_eq!(GetWindowLongW(a.h, GWL_STYLE) as u32 & WS_VISIBLE, 0);
        app.end_capture();
        for _ in 0..50 {
            // ShowWindowAsync can require a synchronous parent notification.
            // Service it just as the real host does, within the same 500 ms.
            let mut msg = zeroed();
            while PeekMessageW(&mut msg, app.h, 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
            if GetWindowLongW(a.h, GWL_STYLE) as u32 & WS_VISIBLE != 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_ne!(GetWindowLongW(a.h, GWL_STYLE) as u32 & WS_VISIBLE, 0);
        let outdated = app.extra.keys[0].clone();
        app.action(Action::Edit(0));
        drop(f);
        app.prune();
        assert_eq!(app.items.len(), 1);
        assert_eq!(app.items[0].c.h, b.h);
        assert_eq!(app.selected, 0);
        assert_eq!(app.page, 0);
        assert!(!app.extra.keys.contains(&outdated));
        assert!(app.unread_order().is_empty());
        assert!(app.extra.edit.is_null());
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn wecom_hotkey_slot_and_release() {
    unsafe {
        let mut app = test_app();
        let (p, mut a) = spawn(85);
        let (_q, mut b) = spawn(86);
        a.kind = 4;
        b.kind = 4;
        let mods = MOD_CONTROL | MOD_SHIFT | MOD_ALT;
        let vk = (0x7c..=0x87)
            .rev()
            .find(|k| RegisterHotKey(app.h, 740, mods, *k) != 0)
            .unwrap();
        let k = mods * 256 + vk;
        UnregisterHotKey(app.h, 740);
        app.cfg["notes"] = json!({"4-1":{"key":k}});
        app.choose(a.clone());
        app.choose(b.clone());
        assert_eq!(app.extra.bindings.0.get("4-1"), Some(&k));
        app.action(Action::Edit(1));
        app.extra.record = true;
        app.summon((k + 0x1000) as usize);
        assert!(app.status.contains("冲突"));
        assert_eq!(app.page, 5);
        app.action(Action::Back);
        app.summon((k + 0x1000) as usize);
        assert_eq!(app.items[app.selected].c.h, a.h);
        drop(p);
        app.prune();
        assert!(app.extra.bindings.0.is_empty());
        assert_ne!(RegisterHotKey(app.h, 740, mods, vk), 0);
        UnregisterHotKey(app.h, 740);
        assert!(app.restore_all());
        app.choose(b.clone());
        assert_eq!(app.extra.bindings.0.get("4-1"), Some(&k));
        assert_eq!(app.account_shortcut(0), k);
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
        let _ = fs::remove_file(app.path);
    }
}

#[test]
fn directwrite_notification_count() {
    notification_count(None)
}
#[test]
fn gdi_notification_count() {
    notification_count(Some("Segoe UI"));
    notification_count(Some("Arial"));
}
fn notification_count(font: Option<&str>) {
    // Render real font outlines on synthetic navigation badges and exercise
    // the same DPI, crop, component and number detection as a managed window.
    unsafe {
        let mut app = test_app();
        let mut total = 0;
        let mut errors = Vec::new();
        for dpi in [96, 120, 144, 168, 192] {
            let scale = |v: i32| (v * dpi + 48) / 96;
            let (width, height) = (scale(80), scale(140));
            let dc = CreateCompatibleDC(null_mut());
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut data = null_mut();
            let dib = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut data, null_mut(), 0);
            assert!(!dib.is_null());
            let old = SelectObject(dc, dib);
            for bold in [false, true] {
                let family = font.map(|name| {
                    let f = CreateFontW(
                        -scale(12),
                        0,
                        0,
                        0,
                        if bold { 700 } else { 400 },
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET as _,
                        0,
                        0,
                        ANTIALIASED_QUALITY as _,
                        0,
                        w(name).as_ptr(),
                    );
                    assert!(!f.is_null());
                    SetBkMode(dc, TRANSPARENT as _);
                    SetTextColor(dc, 0xffffff);
                    let prev = SelectObject(dc, f);
                    (prev, f)
                });
                for count in 1..=100 {
                    let text = if count == 100 {
                        "99+".to_string()
                    } else {
                        count.to_string()
                    };
                    let left = scale(30);
                    let size = scale(18 + 7 * (text.len() as i32 - 1));
                    let rect = RECT {
                        left,
                        top: scale(70),
                        right: left + size,
                        bottom: scale(88),
                    };
                    PatBlt(
                        dc,
                        0,
                        0,
                        width,
                        height,
                        if font.is_some() { BLACKNESS } else { WHITENESS },
                    );
                    assert!(shapes::rounded(
                        dc,
                        rect,
                        scale(9),
                        if font.is_some() { 0xf9454d } else { 0xed2942 },
                        255
                    ));
                    let style = typography::Style {
                        dpi,
                        size: 11,
                        bold,
                        center: true,
                    };
                    if font.is_some() {
                        let mut bounds = rect;
                        assert_ne!(
                            DrawTextW(
                                dc,
                                w(&text).as_ptr(),
                                -1,
                                &mut bounds,
                                DT_CENTER | DT_VCENTER | DT_SINGLELINE
                            ),
                            0
                        );
                    } else {
                        assert!(app.extra.text_cache.draw(dc, rect, &text, style, 0xffffff));
                    }
                    GdiFlush();
                    let p =
                        std::slice::from_raw_parts(data.cast::<u32>(), (width * height) as usize);
                    let observation = vision::inspect_region(
                        p,
                        width as _,
                        height as _,
                        dpi as _,
                        0,
                        Some([10, 17, 50, 57]),
                        false,
                        Default::default(),
                    );
                    total += 1;
                    if observation.count != Some(count) || observation.unknown {
                        errors.push((
                            dpi,
                            bold,
                            count,
                            observation.count.unwrap_or(999),
                            observation.unknown,
                        ));
                    }
                }
                if let Some((prev, f)) = family {
                    SelectObject(dc, prev);
                    DeleteObject(f);
                }
            }
            SelectObject(dc, old);
            DeleteObject(dib);
            DeleteDC(dc);
        }
        app.cleanup();
        DestroyWindow(app.h);
        eprintln!(
            "{} badges: {}/{} exact",
            font.unwrap_or("DirectWrite"),
            total - errors.len(),
            total
        );
        eprintln!(
            "wrong non-fallback {}",
            errors.iter().filter(|v| !v.4).count()
        );
        assert_eq!(total, 1000);
        assert!(errors.is_empty(), "{:?}", &errors[..errors.len().min(20)]);
    }
}

#[test]
fn local_avatar_crop_replace_and_cancel() {
    unsafe {
        let mut app = test_app();
        let (_child, mut c) = spawn(110);
        c.kind = 4;
        app.choose(c);
        let path = std::env::temp_dir().join(format!(
            "fw-avatar-{}-{}.bmp",
            GetCurrentProcessId(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let name = path.to_str().unwrap();
        let bitmap = |center: u32| {
            // A 3:1 horizontal strip. Cropping should retain the middle color
            // and exclude both red end panels.
            let mut bmp = vec![0u8; 54];
            let len = 54 + 192 * 64 * 4;
            bmp[..2].copy_from_slice(b"BM");
            for (offset, n) in [
                (2, len),
                (10, 54),
                (14, 40),
                (18, 192),
                (22, 64),
                (26, 0x200001u32),
            ] {
                bmp[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
            }
            for _ in 0..64 {
                for x in 0..192 {
                    let color = if (64..128).contains(&x) {
                        center
                    } else {
                        0xffff0000
                    };
                    bmp.extend_from_slice(&color.to_le_bytes());
                }
            }
            bmp
        };
        let rect = RECT {
            left: 0,
            top: 0,
            right: 40,
            bottom: 40,
        };
        let display = GetDC(app.h);
        let dc = CreateCompatibleDC(display);
        let image = CreateCompatibleBitmap(display, 40, 40);
        let old = SelectObject(dc, image);
        let bg = CreateSolidBrush(0x333333);
        FillRect(dc, &rect, bg);
        DeleteObject(bg);
        fs::write(&path, bitmap(0xff00ff00)).unwrap();
        app.action(Action::Edit(0));
        app.action(Action::Avatar(2));
        app.extra.note["path"] = json!(name);
        app.action(Action::SaveNote);
        assert_eq!(app.page, 0, "{}", app.status);
        assert_eq!(app.cfg["notes"]["4-1"]["path"], name);
        assert!(app.extra.local_images.draw(dc, name, rect));
        assert_eq!(GetPixel(dc, 0, 0), 0x333333);
        for x in [4, 20, 35] {
            assert_eq!(GetPixel(dc, x, 20), 0x00ff00, "wrong crop at {x}");
        }
        fs::write(&path, bitmap(0xff0000ff)).unwrap();
        assert!(app.extra.local_images.validate(name));
        assert!(app.extra.local_images.draw(dc, name, rect));
        assert_eq!(GetPixel(dc, 20, 20), 0xff0000);
        let old_note = app.cfg["notes"]["4-1"].clone();
        fs::write(&path, b"invalid bitmap").unwrap();
        app.action(Action::Edit(0));
        app.action(Action::Color(2));
        app.action(Action::SaveNote);
        assert_eq!(app.page, 5);
        assert!(app.status.contains("头像"));
        app.action(Action::Back);
        assert_eq!(app.cfg["notes"]["4-1"], old_note);
        assert!(!app.extra.local_images.draw(dc, name, rect));
        fs::remove_file(&path).unwrap();
        assert!(!app.extra.local_images.validate(name));
        assert!(!avatar::account(dc, &[], rect));
        assert!(avatar::account(dc, &[0x0000ff; 1600], rect));
        assert_eq!(GetPixel(dc, 20, 20), 0xff0000);
        assert_eq!(GetPixel(dc, 0, 0), 0x333333);
        SelectObject(dc, old);
        DeleteObject(image);
        DeleteDC(dc);
        ReleaseDC(app.h, display);
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn five_account_hotkeys_through_message_queue() {
    use std::sync::atomic::Ordering;
    unsafe {
        let mut app = Box::new(test_app());
        // This fixture supplies fixed counts. Do not let a simultaneous
        // first sample from the blank mock clients invalidate those counts.
        // The separate live sampler tests cover stale/confirmed transitions.
        app.cfg["badge"] = json!(false);
        let mut processes = vec![];
        let mut keys = vec![];
        let mods = MOD_CONTROL | MOD_ALT | MOD_SHIFT;
        app.cfg["notes"] = json!({});
        for platform in 0..5 {
            let (child, mut client) = spawn(100 + platform);
            client.kind = PLATFORMS[platform % PLATFORMS.len()];
            processes.push(child);
            app.choose(client);
            assert_eq!(app.items.len(), platform + 1);
            // Explicit choices on this window must survive an additional
            // instance. Inserting a note directly would simulate inherited
            // legacy settings, which are deliberately not auto-assigned.
            let key = (0x7c..=0x87)
                .map(|vk| mods * 256 + vk)
                .find(|key| {
                    !keys.contains(key) && RegisterHotKey(app.h, 741, mods, *key & 255) != 0
                })
                .expect("five unoccupied test hotkeys");
            assert_ne!(UnregisterHotKey(app.h, 741), 0);
            app.action(Action::Edit(platform));
            app.record_key(key);
            app.action(Action::SaveNote);
            assert_eq!(app.page, 0, "{}", app.status);
            assert!(app.items[platform].watch.edited);
            assert_eq!(app.account_shortcut(platform), key);
            keys.push(key);
            app.items[platform].unread = 1 + platform as u32;
        }
        app.extra.change_order = false;
        assert_eq!(app.extra.bindings.0.len(), 5);
        const END: u32 = WM_APP + 94;
        for platform in [2, 0, 4, 1, 3] {
            let k = keys[platform];
            let route = app.extra.route.load(Ordering::SeqCst);
            assert_ne!(
                PostMessageW(
                    app.h,
                    WM_HOTKEY,
                    (0x1000 + k) as usize,
                    (mods | (k & 255) << 16) as isize
                ),
                0
            );
            assert_ne!(PostMessageW(app.h, END, 0, 0), 0);
            app = dispatch_messages(app, |m| m.message != END);
            assert_eq!(app.selected, platform);
            assert_eq!(
                app.items[platform].c.kind,
                PLATFORMS[platform % PLATFORMS.len()]
            );
            assert_eq!(GetParent(app.items[platform].frame), app.h);
            assert_ne!(IsWindowVisible(app.h), 0);
            assert_eq!(app.items[platform].unread, 1 + platform as u32);
            // Select cancels any old route, but must not launch an unread action.
            assert_eq!(app.extra.route.load(Ordering::SeqCst), route + 1);
            if platform == 4 {
                app.action(Action::Tray);
                assert_ne!(IsIconic(app.h), 0, "no tray means minimize");
            }
        }
        assert!(app.items.iter().all(|v| v.watch.stale.is_none()));
        assert_eq!(app.unread_order(), vec![4, 3, 2, 1, 0]);
        assert!(app.restore_all());
        assert!(app.extra.bindings.0.is_empty());
        for k in keys {
            assert_ne!(RegisterHotKey(app.h, 740, mods, k & 255), 0);
            UnregisterHotKey(app.h, 740);
        }
        app.cleanup();
        DestroyWindow(app.h);
        let _ = fs::remove_file(&app.path);
        drop(processes);
    }
}

#[test]
fn client_destroy_event_releases_key_without_timer() {
    unsafe {
        let mut app = Box::new(test_app());
        let (_p, mut client) = spawn(93);
        client.kind = 0;
        app.choose(client.clone());
        assert_eq!(app.items.len(), 1);
        app.by_slot(0);
        app.extra.change_order = false;
        let id = app.extra.keys[0].clone();
        let mods = MOD_CONTROL | MOD_SHIFT | MOD_ALT;
        let vk = (0x7c..=0x87)
            .rev()
            .find(|vk| app.bind(&id, mods * 256 + *vk))
            .expect("free test hotkey");
        app.items[0].unread = 8;
        app.action(Action::Edit(0));
        assert_eq!(app.page, 5);
        assert_ne!(PostMessageW(client.h, WM_CLOSE, 0, 0), 0);
        let mut event: MSG = zeroed();
        for _ in 0..200 {
            if PeekMessageW(&mut event, app.h, CLIENT_GONE, CLIENT_GONE, PM_NOREMOVE) != 0
                && IsWindow(client.h) == 0
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(event.message, CLIENT_GONE, "missing destruction event");
        assert_eq!(event.lParam as HWND, client.h);
        assert!(app.items[0].watches(event.wParam, client.h));
        assert!(!app.items[0].watches(event.wParam, app.h));
        const END: u32 = WM_APP + 94;
        assert_ne!(PostMessageW(app.h, END, 0, 0), 0);
        app = dispatch_messages(app, |msg| msg.message != END);
        assert!(app.items.is_empty());
        assert!(app.extra.bindings.0.is_empty());
        assert!(app.unread_order().is_empty());
        assert_eq!(app.page, 0);
        assert!(app.extra.edit.is_null());
        assert_ne!(RegisterHotKey(app.h, 740, mods, vk), 0);
        UnregisterHotKey(app.h, 740);
        app.cleanup();
        DestroyWindow(app.h);
        let _ = fs::remove_file(&app.path);
    }
}

#[test]
fn reowned_wecom_title_hides_then_returns_to_its_client() {
    unsafe {
        let mut app = test_app();
        let (_p, mut c) = spawn(210);
        c.kind = 4;
        ShowWindow(app.h, SW_SHOWNOACTIVATE);
        app.choose(c.clone());
        app.layout(false);
        assert_eq!(app.items.len(), 1);
        assert_ne!(PostMessageW(c.h, WM_APP + 34, 0, 0), 0);
        let name = w(&format!("{}-title", c.name));
        let mut popup = null_mut();
        let mut shown = false;
        for _ in 0..160 {
            let mut m: MSG = zeroed();
            while PeekMessageW(&mut m, app.h, COMPANION, COMPANION, PM_REMOVE) != 0 {
                let window = m.lParam as HWND;
                if pid(window) == c.pid && detect::class(window) == "TitleBarWindow" {
                    shown = true;
                }
                app.items[0].new_companion(m.wParam, window);
            }
            popup = FindWindowW(w("TitleBarWindow").as_ptr(), name.as_ptr());
            if !popup.is_null() && shown && IsWindowVisible(popup) == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(shown && pid(popup) == c.pid);
        assert_eq!(GetWindow(popup, GW_OWNER), app.h);
        assert_eq!(IsWindowVisible(popup), 0);
        assert!(app.restore_all());
        assert_eq!(
            GetWindow(popup, GW_OWNER),
            c.h,
            "title must leave the host before destruction"
        );
        app.cleanup();
        DestroyWindow(app.h);
        for _ in 0..100 {
            let mut m = zeroed();
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&m);
            }
            if IsWindowVisible(popup) != 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_ne!(
            IsWindowVisible(popup),
            0,
            "valid={} owner_matches={} child_visible={} child_min={} hung={}",
            IsWindow(popup),
            GetWindow(popup, GW_OWNER) == c.h,
            IsWindowVisible(c.h),
            IsIconic(c.h),
            IsHungAppWindow(c.h)
        );
        assert_eq!(GetWindow(popup, GW_OWNER), c.h);
    }
}

#[test]
fn repair_minimized_wecom_child_without_resizing_or_minimizing_the_host() {
    unsafe {
        let mut app = test_app();
        let (_p, mut c) = spawn(211);
        c.kind = 4;
        ShowWindow(app.h, SW_SHOWNOACTIVATE);
        app.choose(c.clone());
        app.layout(false);
        assert_eq!(app.items.len(), 1);
        let pos = |h| {
            let mut r = zeroed();
            GetWindowRect(h, &mut r);
            [r.left, r.top, r.right, r.bottom]
        };
        let host = pos(app.h);
        let frame = pos(app.items[0].frame);
        for _ in 0..3 {
            ShowWindow(c.h, SW_MINIMIZE);
            assert_ne!(IsIconic(c.h), 0);
            assert_eq!(IsIconic(app.h), 0);
            app.service_client_frame();
            assert_eq!(IsIconic(c.h), 0);
            assert_eq!(IsIconic(app.h), 0);
            assert_eq!(pos(app.h), host);
            assert_eq!(pos(c.h), frame);
        }
        assert!(app.restore_all());
        assert!(GetParent(c.h).is_null());
        assert_eq!(IsIconic(c.h), 0);
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn dynamic_companion_and_interactive_dialog() {
    unsafe {
        let mut app = test_app();
        let (_p, mut a) = spawn(90);
        a.kind = 3;
        let find = |name: &str| {
            let target = w(&format!("{}-{name}", a.name));
            for _ in 0..120 {
                let found = FindWindowW(null(), target.as_ptr());
                if !found.is_null() && pid(found) == a.pid {
                    return found;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            null_mut()
        };
        let shadow = find("shadow");
        let dialog = find("settings");
        assert_ne!(shadow, null_mut());
        assert_ne!(dialog, null_mut());
        assert_eq!(GetWindow(shadow, GW_OWNER), a.h);
        app.choose(a.clone());
        assert_eq!(app.items.len(), 1);
        PostMessageW(a.h, WM_APP + 33, 0, 0);
        let mut count = 0;
        for _ in 0..120 {
            let mut m: MSG = zeroed();
            while PeekMessageW(&mut m, app.h, COMPANION, COMPANION, PM_REMOVE) != 0 {
                count += 1;
                app.items[0].new_companion(m.wParam, m.lParam as HWND);
            }
            if IsWindowVisible(dialog) != 0 && IsWindowVisible(shadow) == 0 && count >= 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(count >= 2, "only {count} SHOW callbacks");
        assert_eq!(IsWindowVisible(shadow), 0);
        assert_ne!(IsWindowVisible(dialog), 0);
        assert!(app.restore_all());
        for _ in 0..100 {
            let mut m = zeroed();
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&m);
            }
            if IsWindowVisible(shadow) != 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_ne!(
            IsWindowVisible(shadow),
            0,
            "iswindow {} style {:08x} dialog {} owner {} parent {:?} hung {}",
            IsWindow(shadow),
            GetWindowLongW(shadow, GWL_STYLE),
            IsWindowVisible(dialog),
            IsWindowVisible(a.h),
            GetParent(shadow),
            IsHungAppWindow(a.h)
        );
        assert_ne!(IsWindowVisible(dialog), 0);
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn explicit_unread_route_on_owned_fixture() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (_client, c) = spawn(94);
        let mut list = null_mut();
        for _ in 0..60 {
            list = FindWindowExW(c.h, null_mut(), w("FWConversationList").as_ptr(), null());
            if !list.is_null() && !GetDlgItem(list, 11).is_null() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!list.is_null());
        let active = || GetPropW(list, w("FW.Test.Activated").as_ptr()) as usize;
        assert!(!access::try_test_route(c.h, c.pid, false));
        assert_eq!(active(), 0);
        assert!(
            access::try_test_route(c.h, c.pid, true),
            "ordinary unread row did not expose the invoke pattern"
        );
        for _ in 0..50 {
            if active() != 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(active(), 10);
        // Hiding the confirmed first row leaves just a red dot. A second
        // attempt must not invoke that row or invent a destination.
        ShowWindow(GetDlgItem(list, 10), SW_HIDE);
        assert!(!access::try_test_route(c.h, c.pid, true));
        assert_eq!(active(), 10);
    }
}

#[test]
fn free_number_and_initial_order() {
    unsafe {
        let mut app = test_app();
        let (_p, mut first) = spawn(95);
        let (_q, mut second) = spawn(96);
        let (_r, mut third) = spawn(97);
        first.kind = 4;
        second.kind = 4;
        third.kind = 4;
        app.choose(first.clone());
        app.choose(second.clone());
        assert_eq!(app.account(0), "企业微信 1");
        assert_eq!(app.account(1), "企业微信 2");
        let saved: Value = serde_json::from_slice(&fs::read(&app.path).unwrap()).unwrap();
        assert_eq!(saved["order"], json!(["4-1", "4-2"]));
        app.detach(0);
        assert_eq!(app.account(0), "企业微信 2");
        app.choose(third.clone());
        let at = |a: &App, h| a.items.iter().position(|v| v.c.h == h).unwrap();
        assert_eq!(app.account(at(&app, third.h)), "企业微信 1");
        assert_eq!(app.account(at(&app, second.h)), "企业微信 2");
        app.action(Action::Edit(at(&app, third.h)));
        SetWindowTextW(app.extra.edit, w("团队").as_ptr());
        app.action(Action::SaveNote);
        app.choose(first.clone());
        assert_eq!(app.account(at(&app, first.h)), "企业微信 1");
        assert_eq!(app.account(at(&app, second.h)), "企业微信 2");
        assert_eq!(app.account(at(&app, third.h)), "团队");
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn preferences_cancel_keeps_saved_values_and_live_detection_unchanged() {
    unsafe {
        let mut app = test_app();
        app.cfg["theme"] = json!(2);
        app.cfg["badge"] = json!(true);
        app.cfg["hotkey"] = json!(0x346);
        app.cfg["auto"] = json!(false);
        assert!(app.persist());
        let stored = fs::read(&app.path).unwrap();
        let previous = app.cfg.clone();
        app.action(Action::Settings);
        app.action(Action::Theme(1));
        let light_preview = !app.dark();
        app.action(Action::Unread);
        app.action(Action::Auto);
        app.record_key(0);
        let unchanged = app.cfg == previous && fs::read(&app.path).unwrap() == stored;
        app.action(Action::Back);
        let cancelled = app.dark() && app.cfg == previous && fs::read(&app.path).unwrap() == stored;
        app.cleanup();
        DestroyWindow(app.h);
        assert!(
            light_preview && unchanged && cancelled,
            "preview={light_preview} unchanged_before_done={unchanged} cancelled={cancelled}"
        );
    }
}
#[test]
fn settings_common_actions_scroll_without_overlapping_fixed_controls() {
    unsafe {
        use Action::*;
        let mut app = test_app();
        let has = |app: &App, a| app.hits.iter().any(|(_, hit)| *hit == a);
        app.action(Settings);
        app.paint();
        for a in [
            Theme(0),
            Theme(1),
            Theme(2),
            Collapse,
            Startup,
            Auto,
            Unread,
            Hotkey,
            ClearKey,
            Tab(1),
            Tab(2),
            Manage,
            Quit,
        ] {
            assert!(has(&app, a));
        }
        // Small explicitly-sized work area, below the default minimum.
        SetWindowPos(
            app.h,
            null_mut(),
            0,
            0,
            900,
            270,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE,
        );
        app.paint();
        assert!(!has(&app, Hotkey));
        assert!(app.nav_key(VK_NEXT as _));
        app.paint();
        assert!(app.extra.settings_scroll > 0 && has(&app, Hotkey) && !has(&app, Theme(0)));
        for n in [0, 1, 2] {
            app.action(Tab(n));
            assert_eq!(app.extra.settings_scroll, 0);
            for delta in [0, 56, 80, 150, -60, -260] {
                app.scroll_preferences(delta);
                app.paint();
                assert!(has(&app, Quit) && has(&app, Manage));
                let (_, y, _, h) = app.panel_box();
                for (r, a) in &app.hits {
                    if matches!(a, Back | Inert | Tab(_) | Quit | Manage | SaveSettings) {
                        continue;
                    }
                    assert!(
                        r.top >= (y + 58) * app.dpi() / 96
                            && r.top < r.bottom
                            && r.bottom <= (y + h - 94) * app.dpi() / 96
                    );
                }
            }
        }
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn add_account_timeout_releases_wait_and_offers_a_real_retry() {
    unsafe {
        let mut app = test_app();
        app.page = 3;
        let (k, age) = (3, Duration::from_secs(launch::deadline(3) + 1));
        app.extra.ding_background = true;
        app.extra.wait = Some((k, std::time::Instant::now() - age));
        app.extra.wake_request = Some(std::sync::Arc::new(()));
        app.periodic();
        assert!(app.extra.wait.is_none() && app.extra.wake_request.is_none());
        assert_eq!(app.extra.retry_launch, Some(k));
        assert!(app.status.contains("托盘"));
        app.action(Action::Back);
        app.paint();
        assert!(app.hits.iter().any(|(_, a)| *a == Action::Platform(3)));
        app.extra.wait = Some((k, std::time::Instant::now()));
        app.action(Action::CancelLaunch);
        app.paint();
        assert!(app.extra.retry_launch.is_none());
        assert!(!app.hits.iter().any(|(_, a)| *a == Action::Platform(3)));
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn failed_or_elevated_candidates_do_not_offer_a_hidden_bulk_shortcut() {
    unsafe {
        let mut app = test_app();
        let c = Candidate {
            h: null_mut(),
            pid: 897,
            start: 0,
            kind: 3,
            exe: "fixture".into(),
            name: "钉钉".into(),
        };
        app.list.push(c.clone());
        app.paint();
        assert!(app.hits.iter().any(|(_, a)| *a == Action::Bulk));
        app.extra.elevated.insert(c.identity());
        app.paint();
        assert!(app.hits.iter().any(|(_, a)| *a == Action::Manage));
        assert!(!app.hits.iter().any(|(_, a)| *a == Action::Bulk));
        for _ in 0..8 {
            app.nav_key(VK_TAB as _);
            assert!(app.extra.focus != Some(Action::Bulk));
        }
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn preview_uses_a_live_draft_and_cancel_does_not_change_the_saved_avatar() {
    unsafe {
        let mut app = test_app();
        let (_fixture, mut c) = spawn(251);
        c.kind = 0;
        app.choose(c);
        app.action(Action::Edit(0));
        let before = app.cfg["notes"].clone();
        assert!(!app.extra.edit.is_null());
        assert_ne!(SetWindowTextW(app.extra.edit, w("  临时  ").as_ptr()), 0);
        app.action(Action::Avatar(1));
        app.action(Action::Color(2));
        assert_eq!(app.draft_name(), "临时");
        app.paint();
        app.action(Action::Back);
        assert!(app.extra.edit.is_null());
        assert_eq!(app.cfg["notes"], before);
        assert!(app.restore_all());
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn pagination_and_panel_hit_areas() {
    unsafe {
        let mut app = test_app();
        let data = |n: usize| Candidate {
            h: null_mut(),
            pid: 9000 + n as u32,
            start: 0,
            kind: PLATFORMS[n % PLATFORMS.len()],
            exe: "fixture".into(),
            name: format!("窗口 {n}"),
        };
        app.list = (0..13).map(data).collect();
        for (width, height) in [(880, 640), (1160, 770), (1424, 1024)] {
            SetWindowPos(
                app.h,
                null_mut(),
                0,
                0,
                width,
                height,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            for page in [1, 3] {
                app.page = page;
                app.offset = 0;
                app.paint();
                let has = |a: &App, act| a.hits.iter().any(|(_, k)| *k == act);
                assert!(has(&app, Action::Next));
                assert!(!has(&app, Action::Prev));
                for _ in 0..20 {
                    app.nav_key(VK_NEXT as _);
                    app.paint();
                    if !has(&app, Action::Next) {
                        break;
                    }
                }
                assert!(has(&app, Action::Prev) && !has(&app, Action::Next));
                assert!(has(&app, Action::Attach(12)));
                for (a, k) in &app.hits {
                    if matches!(k, Action::Back | Action::Inert) {
                        continue;
                    }
                    assert!(a.left >= 0 && a.top >= 0 && a.bottom <= height && a.right <= width);
                    let center = POINT {
                        x: (a.left + a.right) / 2,
                        y: (a.top + a.bottom) / 2,
                    };
                    let target = app
                        .hits
                        .iter()
                        .rev()
                        .find(|(r, _)| PtInRect(r, center) != 0)
                        .unwrap()
                        .1;
                    assert!(
                        target == *k,
                        "covered control at {}, {}",
                        center.x,
                        center.y
                    );
                }
                assert!(app.nav_key(VK_PRIOR as _));
                app.paint();
                assert!(has(&app, Action::Next));
            }
        }
        app.cleanup();
        DestroyWindow(app.h);
    }
}
