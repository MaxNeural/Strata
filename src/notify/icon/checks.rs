use super::*;

#[test]
fn smooth_upright_digits_through_windows_icon_api() {
    unsafe {
        for size in [16, 20, 24, 28, 32, 36, 40, 48, 64, 80] {
            for n in 0..=10 {
                let original = pixels(n, size);
                let surface = capture::Surface::new(size, size).unwrap();
                let h = mark(n, size);
                assert!(!h.is_null());
                assert_ne!(
                    DrawIconEx(surface.dc, 0, 0, h, size, size, 0, null_mut(), DI_NORMAL),
                    0
                );
                DestroyIcon(h);
                let actual = surface.pixels();
                let mut partial = 0;
                let mut white = 0;
                let mut top = 0;
                let mut bottom = 0;
                assert_eq!(actual[0], 0);
                for (i, &raw) in original.iter().enumerate() {
                    let [b, g, r, a] = raw.to_le_bytes();
                    assert!(r <= a && g <= a && b <= a);
                    if a != 255 {
                        continue;
                    }
                    assert_eq!(
                        raw & 0xffffff,
                        actual[i] & 0xffffff,
                        "size={size} n={n} at {i}"
                    );
                    if (85..248).contains(&g) {
                        partial += 1;
                    }
                    if g > 162 {
                        white += 1;
                        if i < original.len() / 2 {
                            top += 1;
                        } else {
                            bottom += 1;
                        }
                    }
                }
                if n == 0 {
                    assert_eq!((partial, white), (0, 0));
                } else {
                    assert!(
                        partial >= 4 && white >= 4,
                        "size {size} n {n} partial {partial} white {white}"
                    );
                }
                if n == 1 && size >= 24 {
                    // The angled stem belongs at the top, never the bottom.
                    assert!(top > bottom, "size={size} top={top} bottom={bottom}");
                }
            }
            assert_eq!(pixels(10, size), pixels(523, size));
        }
    }
}

#[test]
#[ignore = "export an offscreen sample of the actual HICONs"]
fn render_tray_numbers() {
    unsafe {
        let mut app = tests::test_app();
        let dc = GetDC(app.h);
        let mem = CreateCompatibleDC(dc);
        let screen = CreateCompatibleBitmap(dc, 486, 104);
        let previous = SelectObject(mem, screen);
        for (row, background) in [0x00d9dae9, 0x002c2929].into_iter().enumerate() {
            let y = row as i32 * 52;
            let rect = RECT {
                left: 0,
                top: y,
                right: 486,
                bottom: y + 52,
            };
            let brush = CreateSolidBrush(background);
            FillRect(mem, &rect, brush);
            DeleteObject(brush);
            for (index, n) in (1..=10).chain([0]).enumerate() {
                let icon = mark(n, 32);
                assert!(!icon.is_null());
                assert_ne!(
                    DrawIconEx(
                        mem,
                        7 + index as i32 * 44,
                        y + 10,
                        icon,
                        32,
                        32,
                        0,
                        null_mut(),
                        DI_NORMAL
                    ),
                    0
                );
                DestroyIcon(icon);
            }
        }
        SelectObject(mem, previous);
        tests::output_panel(
            screen,
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("previews/tray-counts.png"),
        );
        DeleteObject(screen);
        DeleteDC(mem);
        ReleaseDC(app.h, dc);
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
#[ignore = "serial GDI and USER accounting"]
fn icon_creation_is_bounded() {
    unsafe {
        let count = || {
            (
                GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS),
                GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS),
            )
        };
        DestroyIcon(mark(1, 32));
        let before = count();
        let start = std::time::Instant::now();
        for i in 0..500 {
            let h = mark(i % 11, 32);
            assert!(!h.is_null());
            assert_ne!(DestroyIcon(h), 0);
        }
        GdiFlush();
        let after = count();
        println!(
            "500 icon replacements, GDI/USER {before:?} -> {after:?}, elapsed {:?}",
            start.elapsed()
        );
        assert!(after.0 <= before.0 + 1 && after.1 <= before.1 + 1);
    }
}
