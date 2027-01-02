//! WeChat can retain native non-client margins inside its Qt child HWND.
//! Keep the outer HWND pinned at (0,0); only clip Strata's own container.
use super::*;

// WINDOWINFO reports both rectangles in screen coordinates. Taking them
// together avoids mixing an old origin with a new size during a DPI change.
pub(super) unsafe fn snapshot(h: HWND) -> Option<WINDOWINFO> {
    let mut info = WINDOWINFO {
        cbSize: size_of::<WINDOWINFO>() as u32,
        ..zeroed()
    };
    (GetWindowInfo(h, &mut info) != 0).then_some(info)
}

pub(super) unsafe fn measure(child: HWND, frame: HWND, dpi: u32) -> Option<[i32; 4]> {
    let mut rect = zeroed();
    if GetWindowRect(frame, &mut rect) == 0 {
        return None;
    }
    insets(rect, &snapshot(child)?, dpi)
}

pub(super) fn insets(frame: RECT, info: &WINDOWINFO, dpi: u32) -> Option<[i32; 4]> {
    let outer = info.rcWindow;
    let inner = info.rcClient;
    if info.dwStyle & (WS_CHILD | WS_VISIBLE | WS_MINIMIZE) != (WS_CHILD | WS_VISIBLE)
        || outer.left != frame.left
        || outer.top != frame.top
        || outer.right.abs_diff(frame.right) > 1
        || outer.bottom.abs_diff(frame.bottom) > 1
        || inner.right <= inner.left
        || inner.bottom <= inner.top
        || inner.right > outer.right
        || inner.bottom > outer.bottom
    {
        return None;
    }
    // Match pin()'s one-pixel size tolerance. Frame-local coordinates
    // can differ from the outer HWND's right/bottom after DPI rounding.
    let edges = [
        inner.left.checked_sub(outer.left)?,
        inner.top.checked_sub(outer.top)?,
        frame.right.checked_sub(inner.right)?.max(0),
        frame.bottom.checked_sub(inner.bottom)?.max(0),
    ];
    // The expected border is small. Reject implausible transitional
    // geometry rather than clipping a whole sidebar or a toolbar.
    let limit = 24 * dpi.clamp(96, 480) as i32 / 96;
    edges
        .iter()
        .all(|n| (0..=limit).contains(n))
        .then_some(edges)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Layout {
    pub frame: [i32; 2],
    pub viewport: [i32; 2],
    pub scale: [i32; 3], // logical layout, host HWND, frame HWND
    pub zoomed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mask {
    layout: Layout,
    pub insets: [i32; 4],
}

impl Layout {
    pub fn resolve(self, old: Option<Mask>, measured: Option<[i32; 4]>) -> Mask {
        // Moving a resize grip changes the viewport before the child has
        // caught up. Never reuse an inset from a different scale or state.
        let cached = old.filter(|m| m.layout.scale == self.scale && m.layout.zoomed == self.zoomed);
        Mask {
            layout: self,
            insets: measured
                .or_else(|| cached.map(|m| m.insets))
                .unwrap_or_default(),
        }
    }
}

impl Mask {
    fn bounds(self) -> [i32; 4] {
        let [_, host, native] = self.layout.scale;
        let [left, top, right, bottom] = self.insets;
        // The sidebar animation changes the viewport without moving the
        // right edge of the native client relative to its full-size frame.
        let [width, height] = self.layout.frame;
        let start = |n: i32| (n * native + host - 1) / host;
        let end = |n: i32| n * native / host;
        [
            start(left),
            start(top),
            end(width - right),
            end(height - bottom),
        ]
    }

    pub unsafe fn intersect(self, region: HRGN) -> bool {
        if self.insets == [0; 4] {
            return true;
        }
        let [l, t, r, b] = self.bounds();
        let client = CreateRectRgn(l, t, r, b);
        if client.is_null() {
            return false;
        }
        let result = CombineRgn(region, region, client, RGN_AND);
        DeleteObject(client);
        result > NULLREGION
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYOUT: Layout = Layout {
        frame: [864, 830],
        viewport: [864, 830],
        scale: [96, 96, 96],
        zoomed: false,
    };

    fn sample() -> WINDOWINFO {
        WINDOWINFO {
            dwStyle: WS_CHILD | WS_VISIBLE,
            rcWindow: RECT {
                left: -864,
                top: 1135,
                right: 0,
                bottom: 1965,
            },
            rcClient: RECT {
                left: -856,
                top: 1135,
                right: -8,
                bottom: 1957,
            },
            ..unsafe { zeroed() }
        }
    }

    #[test]
    fn client_margins_use_physical_edges_even_on_negative_monitors() {
        let mut info = sample();
        let frame = info.rcWindow;
        assert_eq!(insets(frame, &info, 96), Some([8, 0, 8, 8]));
        info.rcClient.left += 5;
        info.rcClient.right -= 4;
        info.rcClient.bottom -= 5;
        assert_eq!(insets(frame, &info, 192), Some([13, 0, 12, 13]));
        info.rcClient = frame;
        assert_eq!(insets(frame, &info, 192), Some([0; 4]));
    }

    #[test]
    fn transient_or_invalid_geometry_does_not_become_a_border() {
        let mut info = sample();
        let frame = info.rcWindow;
        info.rcWindow.left += 1;
        assert_eq!(insets(frame, &info, 96), None);
        info.rcWindow = frame;
        info.rcClient.left = frame.left - 1;
        assert_eq!(insets(frame, &info, 96), None);
        info.rcClient.left = frame.left + 216;
        assert_eq!(insets(frame, &info, 96), None);
        info.rcClient = frame;
        info.dwStyle |= WS_MINIMIZE;
        assert_eq!(insets(frame, &info, 96), None);
    }

    #[test]
    fn mixed_scale_rounding_uses_frame_coordinates() {
        let info = sample();
        let mut frame = info.rcWindow;
        frame.right += 1;
        frame.bottom -= 1;
        assert_eq!(insets(frame, &info, 96), Some([8, 0, 9, 7]));
        frame.right += 1;
        assert_eq!(insets(frame, &info, 96), None);
    }

    #[test]
    fn delayed_measurement_replaces_cache_and_zoom_or_scale_invalidates_it() {
        let empty = LAYOUT.resolve(None, None);
        let edges = [8, 0, 8, 8];
        let real = LAYOUT.resolve(Some(empty), Some(edges));
        assert_ne!(real, empty);
        assert_eq!(LAYOUT.resolve(Some(real), Some(edges)), real);
        assert_eq!(LAYOUT.resolve(Some(real), Some([0; 4])), empty);
        let resized = Layout {
            frame: [900, 880],
            viewport: [900, 880],
            ..LAYOUT
        };
        assert_eq!(resized.resolve(Some(real), None).insets, edges);
        for layout in [
            Layout {
                zoomed: true,
                ..LAYOUT
            },
            Layout {
                scale: [192, 192, 192],
                ..LAYOUT
            },
            Layout {
                scale: [96, 96, 192],
                ..LAYOUT
            },
        ] {
            assert_eq!(layout.resolve(Some(real), None).insets, [0; 4]);
        }
    }

    #[test]
    fn clip_preserves_grip_and_uses_full_client_during_sidebar_animation() {
        let edges = [8, 0, 8, 8];
        let mask = LAYOUT.resolve(None, Some(edges));
        let mixed = Layout {
            scale: [96, 96, 192],
            ..LAYOUT
        };
        assert_eq!(
            mixed.resolve(None, Some(edges)).bounds(),
            [16, 0, 1712, 1644]
        );
        let sliding = Layout {
            viewport: [750, 830],
            ..LAYOUT
        };
        let slide = sliding.resolve(Some(mask), None);
        assert_ne!(mask, slide);
        assert_eq!(slide.bounds(), [8, 0, 856, 822]);
        unsafe {
            // Rectangles here stand in for an already trimmed title and grip.
            for (crop, width, last) in [(mask, 861, 855), (slide, 747, 746)] {
                let r = CreateRectRgn(0, 32, width, 827);
                assert!(!r.is_null());
                assert!(crop.intersect(r));
                assert_eq!(PtInRegion(r, 7, 70), 0);
                assert_ne!(PtInRegion(r, 8, 70), 0);
                assert_eq!(PtInRegion(r, 30, 31), 0);
                assert_ne!(PtInRegion(r, last, 821), 0);
                assert_eq!(PtInRegion(r, last + 1, 821), 0);
                assert_eq!(PtInRegion(r, 100, 822), 0);
                DeleteObject(r);
            }
        }
    }
}
