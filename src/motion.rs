//! The native move/resize loop runs inside DefWindowProc. Reuse only Strata's
//! own rendered UI. No client DC, PrintWindow, profile, shell, or disk access
//! belongs in the per-frame path.
use super::*;
use std::time::{Duration, Instant};

pub const RESIZE_TIMER: usize = 4;
// Throttle instead of repeatedly restarting a debounce timer. A long drag
// must converge while the pointer is still down. Release always fits exactly.
const REFLOW: Duration = Duration::from_millis(64);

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
struct Parts {
    left: Band,
    top: Band,
    bottom: Band,
    welcome: Option<Band>,
    width: i32,
    height: i32,
    dpi: i32,
    side: i32,
    bg: u32,
    key: Option<(usize, u32, u64)>,
}
#[derive(Default)]
pub struct Motion {
    parts: Option<Parts>,
    pub active: bool,
    pub changed: bool,
    pending: Option<Instant>,
}
impl Motion {
    // The welcome card contains only Strata controls, never a chat surface.
    pub(super) unsafe fn slide_welcome(&self, dc: HDC, side: i32, w: i32, h: i32, d: i32) {
        let Some(p) = &self.parts else { return };
        let Some(card) = &p.welcome else { return };
        if p.dpi != d || p.height != h || p.width + p.side != w {
            return;
        }
        let (x, y) = (260 * d / 96, 112 * d / 96);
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
        self.changed = false;
        self.pending = None;
    }
    pub fn end(&mut self) {
        self.active = false;
        self.pending = None;
    }
    pub fn invalidate(&mut self) {
        self.parts = None;
    }
    pub unsafe fn update_row(&self, src: HDC, r: RECT) {
        if let Some(p) = &self.parts {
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
                top: Band::copy(src, s, 0, width, px(54))?,
                bottom: Band::copy(src, s, h - px(18), width, px(18))?,
                welcome: if key.is_none() {
                    Some(Band::copy(
                        src,
                        s + width / 2 - px(260),
                        h / 2 - px(112),
                        2 * px(260),
                        2 * px(112),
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
            rect.top = chrome::frame_top(client.c.kind, d);
            client.layout(rect, true);
        }
        InvalidateRect(self.h, null(), 0);
    }
    pub unsafe fn paint_motion(&self, dc: HDC) -> bool {
        if !self.extra.motion.active || self.page != 0 || dc.is_null() {
            return false;
        }
        let Some(p) = &self.extra.motion.parts else {
            return false;
        };
        let mut rect: RECT = zeroed();
        GetClientRect(self.h, &mut rect);
        let (w, h) = (rect.right - p.side, rect.bottom);
        let px = |v: i32| v * p.dpi / 96;
        if self.dpi() != p.dpi
            || self.side() * p.dpi / 96 != p.side
            || w < px(550)
            || h < px(380)
            || self.items.get(self.selected).map(|v| v.c.identity()) != p.key
        {
            return false;
        }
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
        for (strip, y, n) in [(&p.top, 0, top), (&p.bottom, h - base, base)] {
            ok &= BitBlt(dc, s, y, edge, n, strip.dc, 0, 0, SRCCOPY) != 0;
            ok &= StretchBlt(
                dc,
                s + edge,
                y,
                w - 2 * edge,
                n,
                strip.dc,
                edge,
                0,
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
                p.width - edge,
                0,
                SRCCOPY,
            ) != 0;
        }
        if let Some(card) = &p.welcome {
            ok &= BitBlt(
                dc,
                s + w / 2 - px(260),
                h / 2 - px(112),
                2 * px(260),
                2 * px(112),
                card.dc,
                0,
                0,
                SRCCOPY,
            ) != 0;
        }
        ok
    }
}
