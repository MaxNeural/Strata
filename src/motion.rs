//! The native move/resize loop runs inside DefWindowProc. Reuse only Strata's
//! own rendered UI. No client DC, PrintWindow, profile, shell, or disk access
//! belongs in the per-frame path.
use super::*;
use std::time::{Duration, Instant};

pub const RESIZE_TIMER: usize = 4;
// Throttle instead of repeatedly restarting a debounce timer. A long drag
// must converge while the pointer is still down. Release always fits exactly.
const REFLOW: Duration = Duration::from_millis(44);

pub(super) struct Band {
    pub(super) dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
}
impl Drop for Band {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}
impl Band {
    pub(super) unsafe fn scratch(src: HDC, w: i32, h: i32) -> Option<Self> {
        Self::new(src, w, h, true)
    }
    unsafe fn new(src: HDC, w: i32, h: i32, writable: bool) -> Option<Self> {
        if w <= 0 || h <= 0 {
            return None;
        }
        let dc = CreateCompatibleDC(src);
        if dc.is_null() {
            return None;
        }
        // GDI+ and the text renderer both read and write the animation
        // surface. Keep that work in a small 32-bit DIB, then blit once.
        let bitmap = if writable {
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as _;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut bits = null_mut();
            CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0)
        } else {
            CreateCompatibleBitmap(src, w, h)
        };
        if bitmap.is_null() {
            DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, bitmap);
        if old.is_null() || old as isize == -1 {
            DeleteObject(bitmap);
            DeleteDC(dc);
            return None;
        }
        Some(Self { dc, bitmap, old })
    }
    unsafe fn copy(src: HDC, x: i32, y: i32, w: i32, h: i32) -> Option<Self> {
        let band = Self::new(src, w, h, false)?;
        (BitBlt(band.dc, 0, 0, w, h, src, x, y, SRCCOPY) != 0).then_some(band)
    }
}
// The middle of both horizontal strips is a single solid colour.
// Keep the native-size corners and buttons, stretching only the flat pixel.
pub(super) fn strip_origin(width_dip: i32) -> i32 {
    // Moving antialiased GDI+ strokes by a fractional physical pixel
    // changes their coverage. All supported split scales are quarters.
    (width_dip - 384) / 4 * 4
}
enum Edges {
    Full(Band, Band),
    Packed { strip: Band, width: i32 },
}
pub(super) struct Parts {
    left: Band,
    edges: Edges,
    welcome: Option<Band>,
    width: i32,
    height: i32,
    dpi: i32,
    side: i32,
    bg: u32,
    key: Option<(usize, u32, u64)>,
    work_top: Option<chrome::WorkTop>,
}
#[derive(Default)]
pub struct Motion {
    parts: Option<Parts>,
    #[cfg(all(test, feature = "live-check"))]
    pub full_canvas: bool,
    #[cfg(all(test, feature = "live-check"))]
    pub fixture_dpi: Option<i32>,
    pub active: bool,
    pub changed: bool,
    pub drop_point: Option<POINT>,
    pending: Option<Instant>,
    previous: Option<(RECT, i32)>,
}
// Include the platform icons (-133) and refresh target (+122) in every
// copy of the welcome panel, including intermediate sidebar frames.
const WELCOME_HALF_HEIGHT: i32 = 144;

impl Parts {
    pub(super) fn rail(&self) -> HDC {
        self.left.dc
    }
    pub(super) fn trim(&self) -> (HDC, RECT) {
        let Edges::Packed { strip, width } = &self.edges else {
            unreachable!("only a split surface is drawn directly")
        };
        (
            strip.dc,
            RECT {
                left: 0,
                top: 0,
                right: *width,
                bottom: 54 * self.dpi / 96 + 18 * self.dpi / 96,
            },
        )
    }
    fn matches(&self, r: RECT, d: i32, side: i32) -> bool {
        self.width + self.side == r.right
            && self.height == r.bottom
            && self.dpi == d
            && side == self.side
    }
}

// While the origin is fixed, the only moving artwork is the right edge
// (caption controls) and the bottom band (rail actions and corners). The
// central area is a stretched flat pixel. BeginPaint still respects every
// other region invalidated by Windows, such as an uncovered child.
fn changing_edges(from: RECT, to: RECT, dpi: i32) -> Option<[RECT; 2]> {
    if from.left != to.left || from.top != to.top || dpi < 96 {
        return None;
    }
    let (w, h) = (to.right - to.left, to.bottom - to.top);
    let (old_w, old_h) = (from.right - from.left, from.bottom - from.top);
    if w <= 0 || h <= 0 || old_w <= 0 || old_h <= 0 || (w, h) == (old_w, old_h) {
        return None;
    }
    let left = if w == old_w {
        w
    } else {
        (old_w.min(w) - 190 * dpi / 96).max(0)
    };
    let top = if h == old_h {
        h
    } else {
        (old_h.min(h) - (ui::FOOTER + 6) * dpi / 96).max(0)
    };
    Some([
        RECT {
            left,
            top: 0,
            right: w,
            bottom: top,
        },
        RECT {
            left: 0,
            top,
            right: w,
            bottom: h,
        },
    ])
}
impl Motion {
    // The welcome card contains only Strata controls, never a chat surface.
    pub(super) unsafe fn slide_welcome(&self, dc: HDC, side: i32, w: i32, h: i32, d: i32) {
        let Some(p) = &self.parts else { return };
        let Some(card) = &p.welcome else { return };
        if p.dpi != d || p.height != h || p.width + p.side != w {
            return;
        }
        let (x, y) = (260 * d / 96, WELCOME_HALF_HEIGHT * d / 96);
        let mid = (side + w) / 2;
        let area = RECT {
            left: (sidebar::NARROW * d / 96 + w) / 2 - x,
            top: h / 2 - y,
            right: (sidebar::WIDE * d / 96 + w) / 2 + x + 1,
            bottom: h / 2 + y,
        };
        SetDCBrushColor(dc, p.bg.swap_bytes() >> 8);
        FillRect(dc, &area, GetStockObject(DC_BRUSH) as _);
        BitBlt(dc, mid - x, h / 2 - y, 2 * x, 2 * y, card.dc, 0, 0, SRCCOPY);
    }
    pub fn begin(&mut self) {
        self.active = true;
        self.drop_point = None;
        self.previous = None;
        self.changed = false;
        self.pending = None;
    }
    pub fn end(&mut self) {
        self.active = false;
        self.previous = None;
        self.pending = None;
    }
    pub fn invalidate(&mut self) {
        self.parts = None;
    }
    #[cfg(all(test, feature = "live-check"))]
    pub(crate) fn test_footprint(&self) -> Option<(bool, usize, usize)> {
        let p = self.parts.as_ref()?;
        let top = 54 * p.dpi / 96;
        let bottom = 18 * p.dpi / 96;
        let (packed, w) = match p.edges {
            Edges::Full(_, _) => (false, p.width),
            Edges::Packed { width, .. } => (true, width),
        };
        let stored = (p.height * p.side + w * (top + bottom)) as usize * 4;
        let transient = if packed {
            0
        } else {
            (p.width + p.side) as usize * p.height as usize * 4
        };
        Some((packed, stored, transient))
    }
    // Only the controller's own retained bands. This is used solely on
    // isolated, synthetic fixtures. No window surface is read or saved.
    #[cfg(all(test, feature = "live-check"))]
    pub(crate) unsafe fn test_pixels(&self) -> Vec<u32> {
        let p = self.parts.as_ref().unwrap();
        let w = p.width + p.side;
        let h = p.height;
        let tmp = Band::scratch(p.left.dc, w, h).unwrap();
        assert!(p.present(tmp.dc, p.width, h));
        assert_ne!(GdiFlush(), 0);
        let mut bm: BITMAP = zeroed();
        assert_ne!(
            GetObjectW(
                tmp.bitmap,
                size_of::<BITMAP>() as _,
                std::ptr::addr_of_mut!(bm).cast()
            ),
            0
        );
        assert!(!bm.bmBits.is_null() && bm.bmWidthBytes == 4 * w && bm.bmBitsPixel == 32);
        std::slice::from_raw_parts(bm.bmBits.cast::<u32>(), (w * h) as usize)
            .iter()
            .map(|v| *v & 0xffffff)
            .collect()
    }
    // Compare incremental blits with a whole cached paint on two isolated
    // memory DCs. Cover growth and shrink in each axis, including odd sizes.
    #[cfg(all(test, feature = "live-check"))]
    pub(crate) unsafe fn test_resize_damage(&self) {
        let p = self.parts.as_ref().unwrap();
        let (width, height) = (p.width + p.side, p.height);
        let pitch = width + 67;
        let frames = [(0, 0), (-37, -53), (41, -53), (41, 35), (-53, 43), (0, 0)];
        let inc = Band::scratch(p.left.dc, pitch, height + 65).unwrap();
        let full = Band::scratch(p.left.dc, pitch, height + 65).unwrap();
        let mut prev = None;
        for (dx, dy) in frames {
            let (w, h) = (width + dx, height + dy);
            let curr = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            assert!(p.present(full.dc, w - p.side, h));
            if let Some(old) = prev {
                for r in changing_edges(old, curr, p.dpi).unwrap() {
                    if r.right <= r.left || r.bottom <= r.top {
                        continue;
                    }
                    let saved = SaveDC(inc.dc);
                    assert_ne!(saved, 0);
                    assert!(IntersectClipRect(inc.dc, r.left, r.top, r.right, r.bottom) > 0);
                    assert!(p.present_damage(inc.dc, w - p.side, h, r));
                    assert_ne!(RestoreDC(inc.dc, saved), 0);
                }
            } else {
                assert!(p.present(inc.dc, w - p.side, h));
            }
            // Reproduce partial offscreen travel. Clear each exposed stripe
            // before restoring it so an overlooked blit cannot pass by luck.
            for (left, cols) in [(49, 3), (w - 53, 5), (w - 2, 2)] {
                let damage = RECT {
                    left,
                    right: left + cols,
                    top: 0,
                    bottom: h,
                };
                assert_ne!(PatBlt(inc.dc, left, 0, cols, h, BLACKNESS), 0);
                assert!(p.present_damage(inc.dc, w - p.side, h, damage));
            }
            prev = Some(curr);
            GdiFlush();
            let mut a: BITMAP = zeroed();
            let mut b: BITMAP = zeroed();
            for (band, bm) in [(&inc, &mut a), (&full, &mut b)] {
                assert_ne!(
                    GetObjectW(
                        band.bitmap,
                        size_of::<BITMAP>() as _,
                        std::ptr::from_mut(bm).cast()
                    ),
                    0
                );
                assert!(!bm.bmBits.is_null() && bm.bmWidthBytes == 4 * pitch && bm.bmHeight >= h);
            }
            for y in 0..h {
                let row = |bm: &BITMAP| {
                    std::slice::from_raw_parts(
                        bm.bmBits.cast::<u32>().add((y * pitch) as usize),
                        w as usize,
                    )
                };
                assert!(
                    row(&a)
                        .iter()
                        .zip(row(&b))
                        .all(|(va, vb)| (va ^ vb) & 0xffffff == 0),
                    "partial paint differs at dpi={} w={w} h={h} y={y}",
                    p.dpi
                );
            }
        }
    }
    pub unsafe fn update_row(&self, src: HDC, r: RECT) {
        if let Some(p) = &self.parts {
            if src == p.left.dc {
                return;
            }
            BitBlt(
                p.left.dc,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                src,
                r.left,
                r.top,
                SRCCOPY,
            );
        }
    }
}
impl App {
    // The primary managed view draws directly into the resize cache. There
    // is no native-client sized backing bitmap. Use the full canvas for
    // dialogs, previews, welcome, unsupported dimensions and allocation failure.
    pub(super) unsafe fn split_surface(&mut self, target: HDC, r: RECT, d: i32) -> Option<Parts> {
        if self.page != 0
            || self.extra.drag.is_some()
            || self.extra.slide.is_some()
            || self.extra.focus.is_some()
            || d < 96
            || d % 24 != 0
        {
            return None;
        }
        #[cfg(test)]
        if self.extra.preview.is_some() {
            return None;
        }
        #[cfg(all(test, feature = "live-check"))]
        if self.extra.motion.full_canvas {
            return None;
        }
        let key = Some(self.items.get(self.selected)?.c.identity());
        let side = self.side() * d / 96;
        let width = r.right - side;
        let height = r.bottom;
        if width < 550 * d / 96
            || height < 380 * d / 96
            || i64::from(side) * i64::from(height) > 4_194_304
        {
            return None;
        }
        let trim_width = r.right - strip_origin(r.right * 96 / d) * d / 96;
        if trim_width <= 2 * (190 * d / 96) || trim_width >= width {
            return None;
        }
        if let Some(mut p) = self.extra.motion.parts.take() {
            if p.matches(r, d, side) && matches!(p.edges, Edges::Packed { .. }) {
                p.key = key;
                return Some(p);
            }
        }
        let strip = Band::new(target, trim_width, 54 * d / 96 + 18 * d / 96, false)?;
        Some(Parts {
            left: Band::new(target, side, height, false)?,
            edges: Edges::Packed {
                strip,
                width: trim_width,
            },
            welcome: None,
            width,
            height,
            dpi: d,
            side,
            bg: 0,
            key,
            work_top: None,
        })
    }
    pub(super) unsafe fn retained_rail(&self, r: RECT, d: i32) -> Option<HDC> {
        let p = self.extra.motion.parts.as_ref()?;
        let side = self.side() * d / 96;
        (p.matches(r, d, side)
            && self.items.get(self.selected)?.c.identity() == p.key?
            && matches!(p.edges, Edges::Packed { .. }))
        .then_some(p.rail())
    }
    pub(super) unsafe fn present_split(&mut self, mut parts: Parts, dst: HDC, bg: u32) -> bool {
        parts.bg = bg;
        parts.work_top = self.work_top(parts.width, parts.dpi);
        let ok = parts.present(dst, parts.width, parts.height);
        if ok {
            self.extra.motion.parts = Some(parts);
        }
        ok
    }
    pub unsafe fn remember_surface(&mut self, src: HDC, w: i32, h: i32, d: i32, bg: u32) {
        if self.page != 0 || self.extra.drag.is_some() || w < 1 || h < 1 {
            self.extra.motion.invalidate();
            return;
        }
        let px = |v: i32| v * d / 96;
        let s = px(self.side());
        let width = w - s;
        if width < px(550) || h < px(380) {
            self.extra.motion.invalidate();
            return;
        }
        let key = self.items.get(self.selected).map(|v| v.c.identity());
        // Keep only the rail, title, two lower corners and the optional
        // empty-state card. The central client area never enters this cache.
        self.extra.motion.parts = (|| {
            Some(Parts {
                left: Band::copy(src, 0, 0, s, h)?,
                edges: Edges::Full(
                    Band::copy(src, s, 0, width, px(54))?,
                    Band::copy(src, s, h - px(18), width, px(18))?,
                ),
                welcome: if key.is_none() {
                    Some(Band::copy(
                        src,
                        s + width / 2 - px(260),
                        h / 2 - px(WELCOME_HALF_HEIGHT),
                        2 * px(260),
                        2 * px(WELCOME_HALF_HEIGHT),
                    )?)
                } else {
                    None
                },
                width,
                height: h,
                dpi: d,
                side: s,
                bg,
                key,
                work_top: self.work_top(width, d),
            })
        })();
    }
    pub unsafe fn motion_size(&mut self) {
        if !self.extra.motion.active || self.page != 0 || IsIconic(self.h) != 0 {
            self.sync_extra();
            self.layout(false);
            return;
        }
        if !self.extra.motion.changed {
            self.extra.motion.changed = true;
            self.extra.last_outline = None;
            SetWindowRgn(self.h, null_mut(), 0);
        }
        // Keep the move handler free of cross-process operations. At most
        // one timer is armed. Its callback consumes the latest client area.
        if self.items.get(self.selected).is_some()
            && self.extra.motion.pending.is_none()
            && SetTimer(self.h, RESIZE_TIMER, REFLOW.as_millis() as u32, None) != 0
        {
            self.extra.motion.pending = Some(Instant::now());
        }
        let dpi = self.dpi();
        let mut bounds = zeroed();
        let motion = &mut self.extra.motion;
        if GetWindowRect(self.h, &mut bounds) != 0 {
            let prev = motion.previous.replace((bounds, dpi));
            if let Some((old, scale)) = prev {
                if scale == dpi
                    && motion
                        .parts
                        .as_ref()
                        .is_some_and(|p| p.dpi == dpi && p.key.is_some() && p.welcome.is_none())
                {
                    if let Some(edges) = changing_edges(old, bounds, dpi) {
                        for r in edges {
                            if r.right > r.left && r.bottom > r.top {
                                InvalidateRect(self.h, &r, 0);
                            }
                        }
                        return;
                    }
                }
            }
        } else {
            motion.previous = None;
        }
        InvalidateRect(self.h, null(), 0);
    }
    pub unsafe fn finish_pending_size(&mut self) {
        if !self.extra.motion.active || self.page != 0 || IsIconic(self.h) != 0 {
            return;
        }
        let Some(last) = self.extra.motion.pending.take() else {
            return;
        };
        if let Some(remaining) = REFLOW.checked_sub(last.elapsed()) {
            // A WM_TIMER already in the queue may predate the latest size.
            if SetTimer(
                self.h,
                RESIZE_TIMER,
                (remaining.as_millis() as u32).max(10),
                None,
            ) != 0
            {
                self.extra.motion.pending = Some(last);
            }
            return;
        }
        let mut rect = zeroed();
        GetClientRect(self.h, &mut rect);
        let d = self.dpi();
        rect.left = self.side() * d / 96;
        if let Some(client) = self.items.get_mut(self.selected) {
            rect.top = client.chrome.profile.frame_top(d);
            client.live_size(rect);
        }
        rect.top = 0;
        InvalidateRect(self.h, &rect, 0);
    }
    pub unsafe fn paint_motion(&self, dc: HDC, damage: RECT) -> bool {
        if !self.extra.motion.active || self.page != 0 || dc.is_null() {
            return false;
        }
        let Some(p) = &self.extra.motion.parts else {
            return false;
        };
        let mut rect: RECT = zeroed();
        GetClientRect(self.h, &mut rect);
        let dpi = self.dpi();
        // On the transition frame, reuse only Strata's own cached bands
        // at the new scale. Rebuild them at native resolution on release.
        let scaled = dpi != p.dpi && !GetPropW(self.h, placement::DPI_PENDING).is_null();
        let to_cache = |v: i32| {
            if scaled {
                (v * p.dpi + dpi / 2) / dpi
            } else {
                v
            }
        };
        let (w, h) = (to_cache(rect.right) - p.side, to_cache(rect.bottom));
        let px = |v: i32| v * p.dpi / 96;
        if (dpi != p.dpi && !scaled)
            || self.side() * p.dpi / 96 != p.side
            || w < px(550)
            || h < px(380)
            || self.items.get(self.selected).map(|v| v.c.identity()) != p.key
        {
            return false;
        }
        if !scaled {
            return p.present_damage(dc, w, h, damage);
        }
        let saved = SaveDC(dc);
        if saved == 0 {
            return false;
        }
        let result = SetMapMode(dc, MM_ANISOTROPIC) != 0
            && SetWindowExtEx(dc, w + p.side, h, null_mut()) != 0
            && SetViewportExtEx(dc, rect.right, rect.bottom, null_mut()) != 0
            && p.present(dc, w, h);
        RestoreDC(dc, saved);
        result
    }
}
impl Parts {
    // While translating across a screen edge, Windows frequently exposes just
    // 2–6 columns. Avoid stretching both full bands and touching the other
    // native window's drawing surface for that narrow repaint.
    unsafe fn present_damage(&self, dc: HDC, w: i32, h: i32, area: RECT) -> bool {
        let x = area.left;
        let width = area.right - x;
        let height = area.bottom - area.top;
        if width <= 0 || height <= 0 {
            return true;
        }
        if area.right <= self.side && h == self.height {
            return BitBlt(
                dc,
                x,
                area.top,
                width,
                height,
                self.left.dc,
                x,
                area.top,
                SRCCOPY,
            ) != 0;
        }
        let end = self.side + w;
        if self.welcome.is_none() && x >= end - chrome::BUTTONS * self.dpi / 96 && area.right <= end
        {
            let top = 54 * self.dpi / 96;
            let bottom = 18 * self.dpi / 96;
            let (a, b, base, source) = match &self.edges {
                Edges::Full(a, b) => (a, b, 0, self.width),
                Edges::Packed { strip, width } => (strip, strip, top, *width),
            };
            let src_x = source - (end - x);
            let mut ok = true;
            if area.top < top {
                ok &= BitBlt(dc, x, 0, width, top, a.dc, src_x, 0, SRCCOPY) != 0;
            }
            if area.bottom > h - bottom {
                ok &= BitBlt(dc, x, h - bottom, width, bottom, b.dc, src_x, base, SRCCOPY) != 0;
            }
            let body = RECT {
                left: x,
                right: area.right,
                top: area.top.max(top),
                bottom: area.bottom.min(h - bottom),
            };
            if body.top < body.bottom {
                let old = SetDCBrushColor(dc, self.bg.swap_bytes() >> 8);
                ok &= FillRect(dc, &body, GetStockObject(DC_BRUSH) as _) != 0;
                SetDCBrushColor(dc, old);
            }
            return ok;
        }
        self.present(dc, w, h)
    }
    unsafe fn present(&self, dc: HDC, w: i32, h: i32) -> bool {
        let p = self;
        let px = |v: i32| v * p.dpi / 96;
        let (s, top, base) = (p.side, px(54), px(18));
        // Pin the account stack at the top and the two actions at the
        // bottom. Extend only the solid space between them.
        let footer = px(ui::FOOTER + 6);
        let keep = (p.height.min(h) - footer).max(1);
        let mut ok = BitBlt(dc, 0, 0, s, keep, p.left.dc, 0, 0, SRCCOPY) != 0;
        if keep < h - footer {
            ok &= StretchBlt(
                dc,
                0,
                keep,
                s,
                h - footer - keep,
                p.left.dc,
                0,
                p.height - footer - 1,
                s,
                1,
                SRCCOPY,
            ) != 0;
        }
        ok &= BitBlt(
            dc,
            0,
            h - footer,
            s,
            footer,
            p.left.dc,
            0,
            p.height - footer,
            SRCCOPY,
        ) != 0;
        let body = RECT {
            left: s,
            top,
            right: s + w,
            bottom: h - base,
        };
        SetDCBrushColor(dc, p.bg.swap_bytes() >> 8);
        ok &= FillRect(dc, &body, GetStockObject(DC_BRUSH) as _) != 0;
        // Only stretch an empty part of the title, keeping the native-size
        // window buttons aligned to the right edge at every intermediate size.
        let edge = px(190);
        let borders = match &p.edges {
            Edges::Full(a, b) => [(a, 0, p.width, 0, top), (b, 0, p.width, h - base, base)],
            Edges::Packed { strip, width } => [
                (strip, 0, *width, 0, top),
                (strip, top, *width, h - base, base),
            ],
        };
        for (strip, src_y, strip_width, y, n) in borders {
            ok &= BitBlt(dc, s, y, edge, n, strip.dc, 0, src_y, SRCCOPY) != 0;
            ok &= StretchBlt(
                dc,
                s + edge,
                y,
                w - 2 * edge,
                n,
                strip.dc,
                edge,
                src_y,
                1,
                n,
                SRCCOPY,
            ) != 0;
            ok &= BitBlt(
                dc,
                s + w - edge,
                y,
                edge,
                n,
                strip.dc,
                strip_width - edge,
                src_y,
                SRCCOPY,
            ) != 0;
        }
        if let Some(top) = p.work_top {
            top.paint(dc, s, w, None);
        }
        if let Some(card) = &p.welcome {
            ok &= BitBlt(
                dc,
                s + w / 2 - px(260),
                h / 2 - px(WELCOME_HALF_HEIGHT),
                2 * px(260),
                2 * px(WELCOME_HALF_HEIGHT),
                card.dc,
                0,
                0,
                SRCCOPY,
            ) != 0;
        }
        ok
    }
}
