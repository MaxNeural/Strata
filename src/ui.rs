use super::*;
mod accounts_panel;
mod preferences;

pub(crate) const FOOTER: i32 = 130;
pub(crate) fn account_capacity(height: i32) -> usize {
    // Leave room for the add-account row and both fixed footer actions.
    ((height - FOOTER - 148) / 68).max(1) as usize
}
fn visible_badge(v: &Hosted) -> (u32, bool) {
    if v.unread == 0 && v.watch.provisional() {
        (1, true)
    } else {
        (v.unread, v.watch.unknown)
    }
}
fn rgb(c: u32) -> u32 {
    c.swap_bytes() >> 8
}
pub unsafe fn icon() -> HICON {
    let resource = LoadImageW(
        GetModuleHandleW(null()),
        1usize as _,
        IMAGE_ICON,
        32,
        32,
        LR_DEFAULTCOLOR,
    );
    if !resource.is_null() {
        return resource as _;
    }
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/strata-32.png"));
    CreateIconFromResourceEx(
        bytes.as_ptr(),
        bytes.len() as _,
        1,
        0x00030000,
        32,
        32,
        LR_DEFAULTCOLOR,
    )
}
// A tiny copy of the *unbadged* part of each visible avatar. Badge changes
// need neither another avatar resample nor another name/status text layout.
// Recreate the backing when the row, selection or scale changes.
#[derive(Clone, Copy, PartialEq, Eq)]
struct BadgeKey {
    source: (usize, u32, u64),
    y: i32,
    dpi: i32,
    active: bool,
    hover: bool,
    compact: bool,
    dark: bool,
}
pub struct BadgeBackground {
    key: BadgeKey,
    rect: RECT,
    bitmap: HBITMAP,
    last: (u32, bool),
}
impl Drop for BadgeBackground {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.bitmap);
        }
    }
}
impl BadgeBackground {
    unsafe fn capture(dc: HDC, rect: RECT, key: BadgeKey, last: (u32, bool)) -> Option<Self> {
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        let bmp = CreateCompatibleBitmap(dc, w, h);
        if bmp.is_null() {
            return None;
        }
        let result = Self {
            key,
            rect,
            bitmap: bmp,
            last,
        };
        let copy = CreateCompatibleDC(dc);
        if copy.is_null() {
            return None;
        }
        let old = SelectObject(copy, bmp);
        let ok = BitBlt(copy, 0, 0, w, h, dc, rect.left, rect.top, SRCCOPY);
        SelectObject(copy, old);
        DeleteDC(copy);
        (ok != 0).then_some(result)
    }
    unsafe fn restore(&self, dc: HDC) -> bool {
        let src = CreateCompatibleDC(dc);
        if src.is_null() {
            return false;
        }
        let old = SelectObject(src, self.bitmap);
        let r = self.rect;
        let ok = BitBlt(
            dc,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            src,
            0,
            0,
            SRCCOPY,
        );
        SelectObject(src, old);
        DeleteDC(src);
        ok != 0
    }
}
struct Canvas<'a> {
    text_cache: &'a typography::TextCache,
    artwork: HDC,
    icons: [HICON; 5],
    dc: HDC,
    d: i32,
    fg: u32,
    side: u32,
    line: u32,
    soft: u32,
    accent: u32,
    hover: Option<Action>,
    hits: Vec<(RECT, Action)>,
}
// Win32 drawing helpers take a bounding box, font/paint and alignment together.
#[allow(clippy::too_many_arguments)]
impl Canvas<'_> {
    fn rect(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        let scale = |v: i32| v * self.d / 96;
        RECT {
            left: scale(x),
            top: scale(y),
            right: scale(x + w),
            bottom: scale(y + h),
        }
    }
    // The reusable layer contains the avatar and the platform mark only.
    // Clip it before copying so the active row can change tint independently.
    unsafe fn slide_avatar(&self, x: i32, y: i32, active: bool) -> bool {
        if self.artwork.is_null() || self.artwork == self.dc {
            return false;
        }
        let circle = |r: RECT| CreateEllipticRgn(r.left - 1, r.top - 1, r.right + 1, r.bottom + 1);
        let avatar = circle(if active {
            self.rect(x - 3, y + 7, 46, 46)
        } else {
            self.rect(x, y + 10, 40, 40)
        });
        let mark = circle(self.rect(x + 25, y + 34, 18, 18));
        let level = SaveDC(self.dc);
        let ok = level != 0
            && !avatar.is_null()
            && !mark.is_null()
            && CombineRgn(avatar, avatar, mark, RGN_OR) > 1
            && SelectClipRgn(self.dc, avatar) > 1
            && BitBlt(
                self.dc,
                (x - 4) * self.d / 96,
                (y + 6) * self.d / 96,
                49 * self.d / 96 + 2,
                49 * self.d / 96 + 2,
                self.artwork,
                24 * self.d / 96,
                (y + 6) * self.d / 96,
                SRCCOPY,
            ) != 0;
        if level != 0 {
            RestoreDC(self.dc, level);
        }
        if !avatar.is_null() {
            DeleteObject(avatar);
        }
        if !mark.is_null() {
            DeleteObject(mark);
        }
        ok
    }
    unsafe fn account_badge(&self, item: &Hosted, x: i32, y: i32, compact: bool) {
        let stale = item.watch.stale.filter(|_| !item.watch.provisional());
        let (count, dot) = stale.unwrap_or_else(|| visible_badge(item));
        let badge_color = if stale.is_some() { 0x727987 } else { 0xd91a42 };
        if count > 0 && dot {
            self.panel(x + 30, y + 6, 11, 11, 6, badge_color);
        } else if count > 0 {
            let txt = if count >= 100 {
                "99+".into()
            } else {
                count.to_string()
            };
            let n = 18 + (txt.len() as i32 - 1) * 6;
            let left = x + 46 - n;
            self.panel(left, y + 5, n, 18, 9, badge_color);
            self.label(&txt, left, y + 5, n, 18, 11, 0xffffff, true, true)
        } else if compact && stale.is_some() {
            self.panel(x + 28, y + 5, 18, 18, 9, badge_color);
            self.label("?", x + 28, y + 5, 18, 18, 11, 0xffffff, true, true)
        }
    }
    unsafe fn panel(&self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        if r > 0 && shapes::rounded(self.dc, self.rect(x, y, w, h), r * self.d / 96, c, 255) {
            return;
        }
        let b = CreateSolidBrush(rgb(c));
        let old = SelectObject(self.dc, b);
        let pen = SelectObject(self.dc, GetStockObject(NULL_PEN));
        let a = self.rect(x, y, w, h);
        let k = r * 2 * self.d / 96;
        RoundRect(self.dc, a.left, a.top, a.right + 1, a.bottom + 1, k, k);
        SelectObject(self.dc, pen);
        SelectObject(self.dc, old);
        DeleteObject(b);
    }
    unsafe fn label(
        &self,
        s: &str,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        size: i32,
        c: u32,
        bold: bool,
        center: bool,
    ) {
        let mut r = self.rect(x, y, width, height);
        if s.is_empty() || r.right <= r.left || r.bottom <= r.top {
            return;
        }
        let style = typography::Style {
            dpi: self.d,
            size,
            bold,
            center,
        };
        if self.text_cache.draw(self.dc, r, s, style, c) {
            return;
        }
        let font = CreateFontW(
            -size * self.d / 96,
            0,
            0,
            0,
            if bold { 650 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            0,
            0,
            CLEARTYPE_QUALITY as _,
            0,
            w("Microsoft YaHei UI").as_ptr(),
        );
        let old = SelectObject(self.dc, font);
        SetTextColor(self.dc, rgb(c));
        let s = w(s);
        DrawTextW(
            self.dc,
            s.as_ptr(),
            -1,
            &mut r,
            DT_VCENTER
                | DT_SINGLELINE
                | DT_END_ELLIPSIS
                | DT_NOPREFIX
                | if center { DT_CENTER } else { 0 },
        );
        SelectObject(self.dc, old);
        DeleteObject(font);
    }
    unsafe fn text(&self, s: &str, x: i32, y: i32, width: i32, size: i32, c: u32, bold: bool) {
        self.label(s, x, y, width, 26, size, c, bold, false)
    }

    // Keep glyphs at their original size. Clip a fixed layout while fading
    // in, rather than repeatedly truncating the text to a new ellipsis.
    unsafe fn rail_text(
        &self,
        sw: i32,
        label: &str,
        x: i32,
        y: i32,
        width: i32,
        size: i32,
        color: u32,
        base: u32,
        bold: bool,
    ) {
        let heading = x == 32;
        let end = if heading {
            sidebar::button(sw) - 18
        } else {
            sw - 18
        };
        if sw <= sidebar::NARROW || end <= x {
            return;
        }
        if sw >= sidebar::WIDE {
            // Build a transparent text layer. A baked-in row colour would
            // leave rectangular patches as the selected row fades.
            if self.artwork == self.dc {
                let r = self.rect(x, y, width, 26);
                PatBlt(
                    self.dc,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    BLACKNESS,
                );
            }
            self.text(label, x, y, width, size, color, bold);
            return;
        }
        let phase = if heading {
            sidebar::NARROW + (sw - 142) * 2
        } else {
            sidebar::NARROW + (sw - 96) * 3 / 2
        };
        if phase <= sidebar::NARROW {
            return;
        }
        if !self.artwork.is_null() {
            let left = x - sidebar::between(sw, 6, 0);
            let visible = width.min(end - left);
            let src = self.rect(x, y, visible, 26);
            let w = src.right - src.left;
            let h = src.bottom - src.top;
            let alpha = sidebar::between(phase, 0, 255) as u8;
            if w > 0
                && AlphaBlend(
                    self.dc,
                    left * self.d / 96,
                    src.top,
                    w,
                    h,
                    self.artwork,
                    src.left,
                    src.top,
                    w,
                    h,
                    BLENDFUNCTION {
                        BlendOp: 0,
                        BlendFlags: 0,
                        SourceConstantAlpha: alpha,
                        AlphaFormat: AC_SRC_ALPHA as u8,
                    },
                ) != 0
            {
                return;
            }
        }
        let clip = self.rect(x - 6, y, end - x + 6, 26);
        let level = SaveDC(self.dc);
        if level != 0 {
            IntersectClipRect(self.dc, clip.left, clip.top, clip.right, clip.bottom);
            self.text(
                label,
                x - sidebar::between(sw, 6, 0),
                y,
                width,
                size,
                sidebar::tint(phase, base, color),
                bold,
            );
            RestoreDC(self.dc, level);
        }
    }
    fn hit(&mut self, a: Action, x: i32, y: i32, w: i32, h: i32) {
        self.hits.push((self.rect(x, y, w, h), a))
    }
    unsafe fn btn(&mut self, a: Action, s: &str, x: i32, y: i32, w: i32, h: i32, mode: u8) {
        let over = self.hover == Some(a);
        if mode <= 1 || over {
            self.panel(
                x,
                y,
                w,
                h,
                h / 2,
                if mode == 1 && over {
                    if self.fg > 0x888888 {
                        0x96ecdf
                    } else {
                        0x005e57
                    }
                } else if mode == 1 {
                    self.accent
                } else if over {
                    self.soft
                } else {
                    self.side
                },
            )
        }
        self.label(
            s,
            x,
            y,
            w,
            h,
            14,
            match mode {
                1 => {
                    if self.fg > 0x888888 {
                        0x141922
                    } else {
                        0xffffff
                    }
                }
                2 => self.accent,
                3 => {
                    if self.fg > 0x888888 {
                        0xff9eab
                    } else {
                        0xb01a36
                    }
                }
                _ => self.fg,
            },
            mode != 0,
            true,
        );
        self.hit(a, x, y, w, h)
    }
    unsafe fn row(
        &mut self,
        x: i32,
        y: i32,
        title: &str,
        sub: &str,
        a: Action,
        on: bool,
        muted: u32,
    ) {
        self.text(title, x, y, 310, 14, self.fg, true);
        self.text(sub, x, y + 21, 345, 12, muted, false);
        self.panel(
            x + 354,
            y + 11,
            38,
            23,
            12,
            if on { self.accent } else { 0x78848a },
        );
        self.panel(
            x + 357 + if on { 15 } else { 0 },
            y + 14,
            17,
            17,
            9,
            if on && self.fg > 0x888888 {
                0x112b29
            } else {
                0xffffff
            },
        );
        if a != Action::CombineTray {
            self.panel(x, y + 51, 392, 1, 0, self.line);
        }
        self.hit(a, x, y, 392, 51)
    }
    unsafe fn logo(&self, k: usize, x: i32, y: i32, s: i32) {
        if k < 5 && !self.icons[k].is_null() {
            let r = self.rect(x, y, s, s);
            if DrawIconEx(
                self.dc,
                r.left,
                r.top,
                self.icons[k],
                r.right - r.left,
                r.bottom - r.top,
                0,
                null_mut(),
                DI_NORMAL,
            ) != 0
            {
                return;
            }
        }
        let c = APPS.get(k).map(|a| a.2).unwrap_or(0x637897);
        if k == 0 {
            let eye = (s / 10).max(1);
            self.panel(x, y + s / 6, s * 7 / 10, s * 7 / 12, s / 3, c);
            for off in [2, 5] {
                self.panel(x + off * s / 10, y + s / 3, eye, eye, 1, 0xfafffe);
            }
            self.panel(x + s / 3, y + s * 5 / 12, s * 2 / 3, s / 2, s / 4, 0xe4e8e9);
            for off in [5, 8] {
                self.panel(x + off * s / 10, y + s * 7 / 12, eye, eye, 1, 0x24342a)
            }
        } else {
            self.panel(x, y, s, s, s / 2, c);
            self.label(
                match k {
                    3 => "钉",
                    4 => "企",
                    _ => "窗",
                },
                x,
                y,
                s,
                s,
                (s * 2 / 3).min(13),
                0xffffff,
                true,
                true,
            )
        }
    }
}
impl App {
    pub unsafe fn paint_fly(&self) {
        let f = &self.extra.fly;
        if f.window.is_null() {
            return;
        }
        let dc = GetDC(f.window);
        if dc.is_null() {
            return;
        }
        // Present a complete frame on hover. Avoid briefly exposing the base
        // panel while DirectWrite and GDI+ are drawing the avatar and badge.
        let (width, height) = f.size();
        let buffer = CreateCompatibleDC(dc);
        let bmp = CreateCompatibleBitmap(dc, width, height);
        if buffer.is_null() || bmp.is_null() {
            self.paint_fly_dc(dc);
        } else {
            let old = SelectObject(buffer, bmp);
            self.paint_fly_dc(buffer);
            BitBlt(dc, 0, 0, width, height, buffer, 0, 0, SRCCOPY);
            SelectObject(buffer, old);
        }
        if !bmp.is_null() {
            DeleteObject(bmp);
        }
        if !buffer.is_null() {
            DeleteDC(buffer);
        }
        ReleaseDC(f.window, dc);
    }
    pub unsafe fn paint_fly_dc(&self, dc: HDC) {
        use tray::{Hit, FOOT, LATER_X, ROW, WIDTH};
        let f = &self.extra.fly;
        let dark = self.dark();
        let (fg, bg, soft, line, edge, link) = if dark {
            (0xf1f1f2, 0x29292c, 0x38383c, 0x39393d, 0x505054, 0xa7bce6)
        } else {
            (0x1a1a1a, 0xededf0, 0xe2e3e7, 0xe2e2e5, 0xb8b8ba, 0x576b95)
        };
        SetBkMode(dc, TRANSPARENT as _);
        let cv = Canvas {
            text_cache: &self.extra.text_cache,
            artwork: null_mut(),
            dc,
            icons: self.extra.icons,
            d: f.dpi,
            fg,
            side: bg,
            line,
            soft,
            accent: if dark { 0x76dfcf } else { 0x00756c },
            hover: None,
            hits: vec![],
        };
        let height = f.height();
        cv.panel(0, 0, WIDTH, height, 8, edge);
        cv.panel(1, 1, WIDTH - 2, height - 2, 7, bg);
        for (j, i) in f
            .rows
            .iter()
            .copied()
            .enumerate()
            .skip(f.offset)
            .take(f.cap)
        {
            let Some(v) = self.items.get(i) else { continue };
            let y = ROW * (j - f.offset) as i32;
            if f.hover == Some(Hit::Row(j)) {
                cv.panel(3, y + 3, WIDTH - 6, ROW - 6, 6, soft);
            }
            let note = &self.cfg["notes"][&self.extra.keys[i]];
            let rect = cv.rect(14, y + 14, 36, 36);
            match note["mode"].as_u64().unwrap_or(0) {
                1 => {
                    let color = COLORS
                        [note["color"].as_u64().unwrap_or((i + 1) as u64) as usize % COLORS.len()];
                    let initial = note["name"]
                        .as_str()
                        .and_then(|s| s.chars().next())
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| format!("{:02}", self.number(i)));
                    cv.panel(14, y + 14, 36, 36, 6, color);
                    cv.label(&initial, 14, y + 14, 36, 36, 16, 0xffffff, true, true);
                }
                2 if note["path"]
                    .as_str()
                    .is_some_and(|p| self.extra.local_images.draw_card(dc, p, rect)) => {}
                0 if avatar::portrait(dc, &v.avatar, rect, true) => {}
                _ => cv.logo(v.c.kind, 14, y + 14, 36),
            }
            // Keep the right edge fixed so wider counts never cover the name.
            if v.watch.unknown {
                cv.panel(45, y + 10, 10, 10, 5, 0xff4c4e);
            } else if v.unread > 0 {
                let count = self.amount(i);
                let width = 16 + (count.len() as i32 - 1) * 6;
                cv.panel(58 - width, y + 9, width, 16, 8, 0xff4c4e);
                cv.label(
                    &count,
                    58 - width,
                    y + 9,
                    width,
                    16,
                    11,
                    0xffffff,
                    false,
                    true,
                );
            }
            cv.label(
                &self.account(i),
                62,
                y + 9,
                WIDTH - 76,
                46,
                15,
                fg,
                false,
                false,
            );
        }
        let divider = f.divider();
        let separator = cv.rect(1, divider, WIDTH - 2, 1);
        let brush = CreateSolidBrush(rgb(line));
        FillRect(dc, &separator, brush);
        DeleteObject(brush);
        if f.hover == Some(Hit::Later) {
            cv.panel(
                LATER_X + 2,
                divider + 6,
                WIDTH - LATER_X - 9,
                FOOT - 11,
                6,
                soft,
            );
        }
        cv.label(
            "暂不处理",
            WIDTH - 78,
            divider + 1,
            64,
            FOOT - 1,
            14,
            link,
            false,
            true,
        );
    }
    pub unsafe fn paint(&mut self) {
        // A moving frame invalidates the old edge. Present once on the
        // next rail tick. Final layout always repaints the entire host.
        if self.extra.slide.is_none() {
            self.paint_part(false);
        }
    }
    // Verify only the colored margin of a badge on our own rail. No screen
    // capture, chat surface or per-frame polling. A clipped DC is not a
    // negative reading. Retry the small blit, not a full client redraw.
    pub(crate) unsafe fn verify_badge_surface(&mut self) {
        if self.page != 0
            || self.extra.filter
            || self.extra.rail_queued
            || self.extra.motion.active
            || self.extra.slide.is_some()
            || self.extra.drag.is_some()
            || IsIconic(self.h) != 0
            || IsWindowVisible(self.h) == 0
            || !self.extra.badge_backgrounds.iter().any(|b| b.last.0 > 0)
        {
            return;
        }
        let dc = GetDC(self.h);
        if dc.is_null() {
            return;
        }
        let mut repaint = false;
        for b in &mut self.extra.badge_backgrounds {
            let (n, dot) = b.last;
            if n == 0 {
                continue;
            }
            let key = b.key;
            let left = if key.compact { 24 } else { 28 };
            let x = left
                + if dot {
                    32
                } else if n >= 100 {
                    19
                } else if n >= 10 {
                    25
                } else {
                    31
                };
            let y = key.y + if dot { 11 } else { 14 };
            let (x, y) = (x * key.dpi / 96, y * key.dpi / 96);
            if PtVisible(dc, x, y) == 0 {
                continue;
            }
            let pixel = GetPixel(dc, x, y);
            if pixel != u32::MAX && !badge::red(pixel.swap_bytes() >> 8) {
                // Force a restore even if a clear arrives before DRAW_RAIL.
                // A zero with a dot is never a valid visible_badge result.
                b.last = (0, true);
                repaint = true;
            }
        }
        ReleaseDC(self.h, dc);
        if repaint {
            self.queue_badges();
            self.extra.verify_badges = false;
        }
    }
    pub unsafe fn queue_badges(&mut self) {
        self.extra.verify_badges = true;
        if !self.extra.rail_queued {
            self.extra.rail_queued = PostMessageW(self.h, DRAW_RAIL, 0, 0) != 0;
            if !self.extra.rail_queued {
                self.refresh();
            }
        }
    }
    pub(super) unsafe fn set_hover(&mut self, next: Option<Action>) {
        let old = self.hover;
        if old == next {
            return;
        }
        self.hover = next;
        // A burst of WM_MOUSEMOVE may cross several accounts before the
        // next paint. The cache records what was last *presented* so only
        // those rows, not all intermediate positions, are touched.
        let row = |v| matches!(v, None | Some(Action::Select(_)));
        if row(old)
            && row(next)
            && self.page == 0
            && !self.extra.filter
            && self.extra.drag.is_none()
            && self.extra.slide.is_none()
            && !self.extra.motion.active
            && self.extra.focus.is_none()
            && self.status.is_empty()
            && !self.extra.badge_backgrounds.is_empty()
        {
            self.queue_badges();
        } else {
            self.refresh();
        }
    }
    pub unsafe fn paint_badges(&mut self) {
        self.extra.rail_queued = false;
        self.update_title();
        if self.extra.slide.is_some() {
            return;
        }
        if self.page != 0
            || self.extra.filter
            || self.extra.drag.is_some()
            || self.extra.focus.is_some()
            || self.hits.is_empty()
        {
            self.paint();
            return;
        }
        if IsWindowVisible(self.h) != 0 {
            self.paint_part(true);
        }
    }
    pub(super) unsafe fn paint_part(&mut self, rail_only: bool) {
        self.paint_on(rail_only, true);
    }
    unsafe fn paint_on(&mut self, rail_only: bool, allow_split: bool) {
        use Action::*;
        if IsIconic(self.h) != 0 {
            return;
        }
        let (width, height) = self.size();
        let d = self.dpi();
        if width < 1 || height < 1 {
            return;
        }
        if !rail_only {
            self.refresh_title();
        }
        let target = GetDC(self.h);
        if target.is_null() {
            return;
        }
        let mut r: RECT = zeroed();
        GetClientRect(self.h, &mut r);
        let artwork = self
            .extra
            .slide
            .as_ref()
            .and_then(|s| s.artwork.as_ref())
            .map_or(null_mut(), |a| a.dc);
        let preparing =
            !artwork.is_null() && self.extra.slide.as_ref().is_some_and(|s| s.preparing);
        let split = if !rail_only && allow_split {
            self.split_surface(target, r, d)
        } else {
            None
        };
        let cached = if rail_only && allow_split {
            self.retained_rail(r, d)
        } else {
            None
        };
        let (dc, bmp, old) = if let Some(rail) = split.as_ref().map(motion::Parts::rail).or(cached)
        {
            (rail, null_mut(), null_mut())
        } else if let Some(s) = self.extra.slide.as_ref() {
            debug_assert!(!rail_only);
            (
                if preparing { artwork } else { s.band.dc },
                null_mut(),
                null_mut(),
            )
        } else {
            let bitmap_width = if rail_only {
                self.side() * d / 96
            } else {
                r.right
            };
            let dc = CreateCompatibleDC(target);
            let bmp = CreateCompatibleBitmap(target, bitmap_width, r.bottom);
            let old = SelectObject(dc, bmp);
            if old.is_null() || old as isize == -1 {
                DeleteObject(bmp);
                DeleteDC(dc);
                ReleaseDC(self.h, target);
                return;
            }
            (dc, bmp, old)
        };
        SetBkMode(dc, TRANSPARENT as _);
        let dark = self
            .extra
            .slide
            .as_ref()
            .map_or_else(|| self.dark(), |s| s.dark);
        let [fg, muted, bg, side, line, soft, accent, card, outer] = if dark {
            [
                0xf2f6f6, 0xb5c1c2, 0x181b1d, 0x262b2e, 0x343c40, 0x1c4542, 0x76dfcf, 0x202527,
                0x101314,
            ]
        } else {
            [
                0x172629, 0x59676b, 0xffffff, 0xf4f7f8, 0xe1e8ea, 0xdcf3ee, 0x00756c, 0xffffff,
                0xeaf0f2,
            ]
        };
        let mut cv = Canvas {
            text_cache: &self.extra.text_cache,
            artwork,
            icons: self.extra.icons,
            dc,
            d,
            fg,
            side,
            line,
            soft,
            accent,
            hover: self.hover,
            hits: vec![],
        };
        let sw = if preparing {
            sidebar::WIDE
        } else {
            self.side()
        };
        let compact = sw == sidebar::NARROW;
        let narrow_icon = sw < (sidebar::NARROW + sidebar::WIDE) / 2;
        let rail_bg = sidebar::tint(sw, if dark { side } else { 0xffffff }, side);
        // The right and lower resize grips are cut out of the native frame
        // too. Fill them with the same tint as the caption, including the
        // cached surface used during live resizing.
        let title_bg = self.caption_background(bg);
        let frame_bg = if self.page == 0 || !self.extra.surface.sheet.is_null() {
            title_bg
        } else {
            bg
        };
        if !rail_only {
            if preparing {
                // This offscreen layer is sampled only at the avatar and
                // glyph locations. Shadows and controls stay on the live band.
                cv.panel(0, 0, sw + 2, height + 2, 0, rail_bg);
            } else {
                // Between the two rounded ends each row of the empty panel
                // is identical. Shade a short strip once, then extend only its
                // flat middle. Icons, avatars and glyphs are drawn afterwards.
                let panel_height = if self.extra.slide.is_some()
                    || (split.is_some() && height * d / 96 == r.bottom && d % 96 == 0)
                {
                    height.min(88)
                } else {
                    height
                };
                let bottom = if panel_height == height {
                    r.bottom
                } else {
                    panel_height * d / 96
                };
                let content = RECT {
                    left: sw * d / 96,
                    bottom,
                    ..r
                };
                cv.panel(0, 0, width + 2, panel_height + 2, 0, outer);
                if split.is_none() && !shapes::rounded(dc, content, 14 * d / 96, frame_bg, 255) {
                    cv.panel(sw, 0, width - sw + 1, panel_height + 1, 14, frame_bg);
                }
                let side_corner = sidebar::between(sw, 24, 16);
                for k in (1..=6).rev() {
                    shapes::rounded(
                        dc,
                        cv.rect(12 - k, 13 - k, sw - 24 + 2 * k, panel_height - 24 + 2 * k),
                        (side_corner + k) * d / 96,
                        if dark { 0x030303 } else { 0x384775 },
                        if dark { 11 } else { 4 },
                    );
                }
                cv.panel(12, 12, sw - 24, panel_height - 24, side_corner, rail_bg);
                if let Some(band_width) = self
                    .extra
                    .slide
                    .as_ref()
                    .map(|s| s.band_width)
                    .or_else(|| split.as_ref().map(|_| sw * d / 96))
                {
                    let half = bottom / 2;
                    let end = r.bottom - (bottom - half);
                    if bottom < r.bottom
                        && (BitBlt(dc, 0, end, band_width, bottom - half, dc, 0, half, SRCCOPY)
                            == 0
                            || StretchBlt(
                                dc,
                                0,
                                half,
                                band_width,
                                end - half,
                                dc,
                                0,
                                half - 1,
                                band_width,
                                1,
                                SRCCOPY,
                            ) == 0)
                    {
                        ReleaseDC(self.h, target);
                        if split.is_some() {
                            drop(split);
                            self.paint_on(false, false);
                        } else {
                            self.layout(false);
                        }
                        return;
                    }
                }
            }
            cv.rail_text(sw, "我的账号", 32, 31, 122, 16, fg, rail_bg, false);
            let cx = sidebar::button(sw);
            if self.hover == Some(Collapse) {
                cv.panel(cx - 16, 28, 32, 32, 9, soft)
            }
            cv.hit(Collapse, cx - 16, 28, 32, 32);
            shapes::stroke(
                dc,
                (cx, 44),
                d,
                muted,
                1.55,
                &[
                    &[
                        (-7, -7),
                        (7, -7),
                        (8, -6),
                        (8, 6),
                        (7, 7),
                        (-7, 7),
                        (-8, 6),
                        (-8, -6),
                        (-7, -7),
                    ],
                    if narrow_icon {
                        &[(-3, -7), (-3, 7)]
                    } else {
                        &[(3, -7), (3, 7)]
                    },
                    if narrow_icon {
                        &[(1, -3), (4, 0), (1, 3)]
                    } else {
                        &[(-1, -3), (-4, 0), (-1, 3)]
                    },
                ],
            );
        }
        let rows: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, v)| !self.extra.filter || v.unread > 0)
            .collect();
        let cap = account_capacity(height);
        self.scroll = self.scroll.min(rows.len().saturating_sub(cap));
        let visible = &rows[self.scroll..(self.scroll + cap).min(rows.len())];
        let cacheable = self.page == 0
            && self.extra.slide.is_none()
            && !self.extra.filter
            && self.extra.drag.is_none()
            && self.extra.focus.is_none()
            && visible.iter().all(|(_, v)| v.watch.stale.is_none());
        let make_key = |slot: usize, i: usize, item: &Hosted| BadgeKey {
            source: item.c.identity(),
            y: 76 + slot as i32 * 68,
            dpi: d,
            active: i == self.selected,
            hover: self.hover == Some(Select(i)),
            compact,
            dark,
        };
        let patch = rail_only
            && cacheable
            && visible.len() == self.extra.badge_backgrounds.len()
            && visible.iter().enumerate().all(|(slot, &(i, item))| {
                let saved = &self.extra.badge_backgrounds[slot];
                let next = make_key(slot, i, item);
                if saved.key.hover != next.hover && cached.is_some() {
                    return BadgeKey {
                        hover: next.hover,
                        ..saved.key
                    } == next;
                }
                saved.key == next && (saved.last == visible_badge(item) || saved.restore(dc))
            });
        if !patch && cached.is_some() {
            // A changed row layout needs a new static rail, not a partial
            // repaint over text, hover targets or the retained footer.
            ReleaseDC(self.h, target);
            self.paint_on(false, true);
            return;
        }
        if !patch {
            self.extra.badge_backgrounds.clear();
            if rail_only {
                cv.panel(12, 70, sw - 24, height - 80, 0, rail_bg);
            }
        }
        let mut dirty = Vec::new();
        for (slot, &(i, item)) in visible.iter().enumerate() {
            let key = make_key(slot, i, item);
            let y = key.y;
            let x = sidebar::between(sw, 24, 28);
            let hover_change = patch && key.hover != self.extra.badge_backgrounds[slot].key.hover;
            if patch && !hover_change {
                let saved = &mut self.extra.badge_backgrounds[slot];
                let value = visible_badge(item);
                if value != saved.last {
                    cv.account_badge(item, x, y, compact);
                    dirty.push(saved.rect);
                    saved.last = value;
                }
                continue;
            }
            if hover_change {
                // Erase one complete row plus its antialiased outline, staying
                // inside the solid part of the rail at every supported DPI.
                let r = cv.rect(14, y - 1, sw - 28, 62);
                SetDCBrushColor(dc, rgb(rail_bg));
                FillRect(dc, &r, GetStockObject(DC_BRUSH) as _);
                dirty.push(r);
            }
            let a = Select(i);
            let active = i == self.selected;
            let row_bg = if active {
                sidebar::tint(sw, rail_bg, soft)
            } else if self.hover == Some(a) {
                line
            } else {
                rail_bg
            };
            if !compact && (active || self.hover == Some(a)) {
                cv.panel(18, y, sw - 36, 60, sidebar::between(sw, 26, 12), row_bg)
            } else if compact && !active && self.hover == Some(a) {
                cv.panel(17, y + 3, 54, 54, 27, soft)
            }
            let note = &self.cfg["notes"][&self.extra.keys[i]];
            let name = self.account(i);
            if !cv.slide_avatar(x, y, active) {
                if active {
                    cv.panel(x - 3, y + 7, 46, 46, 23, accent);
                    cv.panel(x - 1, y + 9, 42, 42, 21, rail_bg);
                }
                self.account_artwork(
                    &cv,
                    i,
                    note,
                    note["name"].as_str().unwrap_or(""),
                    (x + 20, y + 30),
                );
            }
            let stale = item.watch.stale;
            if cacheable {
                if let Some(saved) = BadgeBackground::capture(
                    dc,
                    cv.rect(x + 13, y + 3, 36, 22),
                    key,
                    visible_badge(item),
                ) {
                    if hover_change {
                        self.extra.badge_backgrounds[slot] = saved;
                    } else {
                        self.extra.badge_backgrounds.push(saved);
                    }
                } else if hover_change {
                    self.extra.badge_backgrounds.clear();
                    ReleaseDC(self.h, target);
                    self.refresh();
                    return;
                }
            }
            if !preparing {
                cv.account_badge(item, x, y, compact);
            }
            if !compact {
                cv.rail_text(sw, &name, 78, y + 7, 120, 15, fg, row_bg, active);
                cv.rail_text(
                    sw,
                    &format!(
                        "{} · {}",
                        item.c.platform(),
                        if item.watch.paused {
                            "内存保护中"
                        } else if stale.is_some() {
                            "未读待确认"
                        } else {
                            "已接入"
                        }
                    ),
                    78,
                    y + 28,
                    119,
                    12,
                    muted,
                    row_bg,
                    false,
                )
            }
            if let Some(drag) = self.extra.drag.filter(|d| d.moved && i == d.target) {
                cv.panel(
                    19,
                    y + if drag.target > drag.from { 61 } else { -3 },
                    sw - 38,
                    3,
                    1,
                    accent,
                );
            }
            cv.hit(a, 12, y, sw - 24, 60)
        }
        #[cfg(test)]
        if let Some(px) = &mut self.extra.badge_probe {
            if let Some(saved) = self.extra.badge_backgrounds.first() {
                let rect = saved.rect;
                px.clear();
                for y in rect.top..rect.bottom {
                    for x in rect.left..rect.right {
                        px.push(GetPixel(dc, x, y));
                    }
                }
            }
        }
        if rail_only {
            let count = rows.len().saturating_sub(self.scroll).min(cap) as i32;
            if !patch && count > 0 {
                dirty.push(cv.rect(14, 76, sw - 28, (count - 1) * 68 + 60));
            }
            for r in dirty {
                self.extra.motion.update_row(dc, r);
                if BitBlt(
                    target,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    dc,
                    r.left,
                    r.top,
                    SRCCOPY,
                ) == 0
                {
                    self.extra.badge_backgrounds.clear();
                    InvalidateRect(self.h, null(), 0);
                    break;
                }
            }
            if cached.is_none() {
                SelectObject(dc, old);
                DeleteObject(bmp);
                DeleteDC(dc);
            }
            ReleaseDC(self.h, target);
            return;
        }
        let no_unread = rows.is_empty() && self.extra.filter;
        if no_unread {
            cv.label(
                if self.items.iter().any(|v| v.watch.stale.is_some()) {
                    "待确认"
                } else {
                    "无未读"
                },
                12,
                82,
                sw - 24,
                36,
                if compact { 12 } else { 14 },
                muted,
                false,
                true,
            );
        }
        let y = 76 + 68 * rows.len().min(cap) as i32 + if no_unread { 48 } else { 0 };
        let xx = sidebar::between(sw, 24, 28);
        if self.hover == Some(Launch) && self.page == 0 {
            cv.panel(18, y + 3, sw - 36, 54, if compact { 27 } else { 13 }, soft)
        }
        if !preparing {
            shapes::ring(dc, cv.rect(xx + 1, y + 11, 38, 38), d, 0x929399);
            shapes::stroke(
                dc,
                (xx + 20, y + 30),
                d,
                muted,
                1.6,
                &[&[(-6, 0), (6, 0)], &[(0, -6), (0, 6)]],
            );
        }
        if !compact {
            cv.rail_text(sw, "添加账号", 78, y + 17, 110, 14, muted, rail_bg, false)
        }
        cv.hit(Launch, 12, y, sw - 24, 60);
        for (i, (a, name)) in [
            (
                Filter,
                if self.extra.filter {
                    "显示全部"
                } else {
                    "只看未读"
                },
            ),
            (Settings, "设置"),
        ]
        .iter()
        .enumerate()
        {
            let y = height - [FOOTER, 68][i];
            if self.hover == Some(*a) || i == 0 && self.extra.filter {
                cv.panel(18, y, sw - 36, 44, 10, soft)
            }
            let c = if i == 0 && self.extra.filter {
                accent
            } else {
                fg
            };
            let center = sidebar::between(sw, 44, 46);
            if !preparing {
                if i == 0 {
                    shapes::stroke(
                        dc,
                        (center, y + 22),
                        d,
                        c,
                        1.5,
                        &[
                            &[(-8, -6), (8, -6), (8, 6), (-8, 6), (-8, -6)],
                            &[(-7, -5), (0, 1), (7, -5)],
                        ],
                    )
                } else {
                    shapes::gear(dc, (center, y + 22), d, c);
                }
            }
            if !compact {
                cv.rail_text(
                    sw,
                    name,
                    69,
                    y + 9,
                    124,
                    14,
                    c,
                    if i == 0 && self.extra.filter {
                        soft
                    } else {
                        rail_bg
                    },
                    false,
                )
            }
            cv.hit(*a, 14, y, sw - 28, 44)
        }
        if preparing {
            ReleaseDC(self.h, target);
            return;
        }
        if releases::configured() && self.extra.updates.available() {
            cv.panel(sidebar::between(sw, 52, 98), height - 62, 8, 8, 4, 0xe62b49)
        }
        cv.panel(26, height - 77, sw - 52, 1, 0, line);
        // Only corners and buttons vary horizontally on the host chrome.
        // Draw the controls in local strip coordinates but hit-test them
        // against their original client coordinates at all display scales.
        let caption_width = if let Some(p) = split.as_ref() {
            let (edge, bounds) = p.trim();
            SetDCBrushColor(edge, rgb(outer));
            if FillRect(edge, &bounds, GetStockObject(DC_BRUSH) as _) == 0
                || !shapes::rounded(edge, bounds, 14 * d / 96, frame_bg, 255)
            {
                ReleaseDC(self.h, target);
                drop(split);
                self.paint_on(false, false);
                return;
            }
            cv.dc = edge;
            width - motion::strip_origin(width)
        } else {
            width
        };
        let cap_height = self.caption_profile().button_height();
        for (i, act) in [Min, Max, Close].iter().enumerate() {
            let from_right = chrome::BUTTONS - i as i32 * chrome::BUTTON_WIDTH;
            let x = caption_width - from_right;
            let over = self.hover == Some(*act);
            let is_dark = (title_bg >> 8 & 255) < 128;
            if over {
                cv.panel(
                    x,
                    0,
                    chrome::BUTTON_WIDTH,
                    cap_height - 1,
                    5,
                    if *act == Close {
                        0xc42b1c
                    } else if is_dark {
                        0x434343
                    } else {
                        0xe5e6ea
                    },
                )
            }
            let col = if over && *act == Close || is_dark {
                0xf0f1f4
            } else {
                0x2c3039
            };
            let path: &[&[(i32, i32)]] = match act {
                Min => &[&[(-5, 0), (5, 0)]],
                Max if IsZoomed(self.h) != 0 => &[
                    &[(-4, -2), (-4, 5), (3, 5), (3, -2), (-4, -2)],
                    &[(-2, -3), (-2, -5), (5, -5), (5, 3), (4, 3)],
                ],
                Max => &[&[(-5, -5), (-5, 5), (5, 5), (5, -5), (-5, -5)]],
                _ => &[&[(-5, -5), (5, 5)], &[(-5, 5), (5, -5)]],
            };
            shapes::stroke(
                cv.dc,
                (x + chrome::BUTTON_WIDTH / 2, cap_height / 2),
                d,
                col,
                1.15,
                path,
            );
            // Anchor hit boxes to the physical right edge, including the
            // fractional pixel lost when converting the window width to DIPs.
            cv.hits.push((
                RECT {
                    left: r.right - from_right * d / 96,
                    right: r.right - (from_right - chrome::BUTTON_WIDTH) * d / 96,
                    top: 0,
                    bottom: cap_height * d / 96,
                },
                *act,
            ));
        }
        cv.dc = dc;
        if self.items.is_empty() && self.page == 0 {
            self.welcome(&mut cv, (width + sw) / 2, height / 2, muted);
        }
        if self.page != 0 {
            cv.hits.clear();
            let tint = CreateCompatibleDC(dc);
            let pix = CreateCompatibleBitmap(dc, 1, 1);
            let prev = SelectObject(tint, pix);
            SetPixel(tint, 0, 0, 0);
            if self.page != 4 {
                AlphaBlend(
                    dc,
                    0,
                    0,
                    // With a live child the dialog shade already covers
                    // its frame. Tinting the whole HWND darkens the exposed
                    // grips and caption twice.
                    if self.extra.surface.shade.is_null() {
                        r.right
                    } else {
                        sw * d / 96
                    },
                    r.bottom,
                    tint,
                    0,
                    0,
                    1,
                    1,
                    BLENDFUNCTION {
                        BlendOp: 0,
                        BlendFlags: 0,
                        SourceConstantAlpha: 125,
                        AlphaFormat: 0,
                    },
                );
            }
            SelectObject(tint, prev);
            DeleteObject(pix);
            DeleteDC(tint);
            let (x, y, ww, hh) = self.panel_box();
            if self.page == 4 {
                for e in (1..=9).rev() {
                    shapes::rounded(
                        dc,
                        cv.rect(x - e, y - e + 2, ww + 2 * e, hh + 2 * e),
                        (10 + e) * d / 96,
                        0x111520,
                        if dark { 15 } else { 6 },
                    );
                }
                cv.panel(x - 1, y - 1, ww + 2, hh + 2, 11, line);
            }
            cv.panel(x, y, ww, hh, if self.page == 4 { 10 } else { 16 }, card);
            cv.hit(Inert, x, y, ww, hh);
            let l = x + 24;
            let b = y + hh;
            if self.page != 4 {
                cv.text(
                    match (self.page, self.extra.tab) {
                        (2, 1) => "窗口行为",
                        (2, 2) => "关于 Strata",
                        _ => ["", "窗口管理", "设置", "添加账号", "", "修改备注与标识"]
                            [self.page as usize],
                    },
                    l,
                    y + 21,
                    240,
                    18,
                    fg,
                    true,
                );
                cv.btn(Back, "×", x + ww - 56, y + 17, 32, 32, 4)
            }
            match self.page {
                2 => self.paint_preferences(&mut cv, muted),

                1 | 3 => {
                    let manage = self.page == 1;
                    let start = if manage { y + 88 } else { y + 376 };
                    if manage {
                        cv.text(
                            &format!(
                                "已接入 {} 个，独立运行 {} 个",
                                self.items.len(),
                                self.list.len()
                            ),
                            l,
                            y + 55,
                            350,
                            13,
                            muted,
                            false,
                        );
                        cv.btn(Refresh, "刷新列表", l, b - 113, 90, 36, 2);
                        if self.list.iter().any(|c| c.kind < 5) {
                            cv.btn(Bulk, "一键接入", l + 126, b - 113, 96, 36, 2)
                        }
                        cv.btn(Launch, "添加账号", l + 260, b - 113, 90, 36, 2);
                        cv.btn(Settings, "返回设置", l + 130, b - 60, 88, 38, 0);
                        cv.btn(Back, "完成", l + 230, b - 60, 122, 38, 1);
                        cv.btn(
                            All,
                            if self.all {
                                "仅聊天窗口"
                            } else {
                                "其他窗口"
                            },
                            l,
                            b - 60,
                            108,
                            38,
                            0,
                        );
                    } else {
                        let hint = if let Some((k, start)) = self.extra.wait {
                            let left =
                                launch::deadline(k).saturating_sub(start.elapsed().as_secs());
                            let elapsed = (launch::deadline(k) - left) * 384 / launch::deadline(k);
                            cv.panel(l, y + 85, 384, 3, 1, line);
                            cv.panel(l, y + 85, elapsed.max(3) as i32, 3, 1, accent);
                            format!(
                                "等待{}主窗口 · 还剩 {} 分 {:02} 秒",
                                APPS[k].0,
                                left / 60,
                                left % 60
                            )
                        } else {
                            String::new()
                        };
                        cv.text(
                            if self.extra.wait.is_some() {
                                &hint
                            } else {
                                "启动应用，或从下方选择已发现的独立窗口接入。"
                            },
                            l,
                            y + 54,
                            if self.extra.wait.is_some() { 280 } else { 384 },
                            13,
                            muted,
                            false,
                        );
                        for (row, i) in PLATFORMS.into_iter().enumerate() {
                            let s = APPS[i].0;
                            let xx = l;
                            let yy = y + 92 + row as i32 * 58;
                            let waiting = self.extra.wait.is_some_and(|(k, _)| k == i);
                            let busy = self
                                .extra
                                .wait
                                .is_some_and(|(k, t)| k == i && t.elapsed().as_secs() < 8);
                            cv.panel(
                                xx,
                                yy,
                                384,
                                48,
                                12,
                                if waiting || self.hover == Some(Platform(i)) {
                                    soft
                                } else {
                                    side
                                },
                            );
                            cv.logo(i, xx + 16, yy + 12, 24);
                            cv.text(s, xx + 50, yy + 11, 130, 14, fg, true);
                            let mut candidates = self.list.iter().filter(|c| c.kind == i);
                            let first = candidates.next().map(Candidate::identity);
                            let count = usize::from(first.is_some()) + candidates.count();
                            let hint = if waiting && !busy {
                                "重新检测并重试 →".into()
                            } else if busy {
                                "等待主窗口…".into()
                            } else if self.extra.retry_launch == Some(i) && count == 0 {
                                "重试 →".into()
                            } else if count > 1 {
                                format!("{count} 个窗口 · 选择")
                            } else if first.is_some_and(|key| self.extra.elevated.contains(&key)) {
                                "需要管理员权限 →".into()
                            } else if first.is_some_and(|key| self.extra.failed.contains_key(&key))
                            {
                                "重新接入 →".into()
                            } else if count == 1 {
                                "直接接入 →".into()
                            } else if self.items.iter().any(|v| v.c.kind == i) {
                                if i == 0 {
                                    "添加其他账号 →"
                                } else {
                                    "切换到此账号 →"
                                }
                                .into()
                            } else {
                                "启动或唤醒 →".into()
                            };
                            cv.label(
                                &hint,
                                xx + 222,
                                yy,
                                154,
                                48,
                                12,
                                if waiting || count > 0 || self.extra.retry_launch == Some(i) {
                                    accent
                                } else {
                                    muted
                                },
                                false,
                                true,
                            );
                            if !busy {
                                cv.hit(Platform(i), xx, yy, 384, 48)
                            }
                        }
                        cv.panel(l, y + 270, 384, 28, 7, side);
                        cv.text(
                            "按住 Shift 点击应用，可手动选择启动程序",
                            l + 10,
                            y + 271,
                            360,
                            12,
                            muted,
                            false,
                        );
                        cv.text("已发现的独立窗口", l, y + 315, 256, 14, fg, true);
                        if self.list.iter().any(|c| c.kind < 5) {
                            cv.btn(Bulk, "一键接入", l + 284, y + 312, 100, 32, 2)
                        } else if self.extra.wait.is_none() && !self.extra.paths[0].is_empty() {
                            let label = if self.blank_weixin().is_some() {
                                "唤醒空白微信窗口"
                            } else {
                                "从托盘唤醒微信"
                            };
                            cv.btn(WakeWeixin, label, l + 236, y + 312, 148, 32, 2);
                        }
                        if self.extra.wait.is_some() {
                            cv.btn(CancelLaunch, "取消等待", l + 286, y + 51, 98, 32, 2)
                        }
                        cv.text(
                            if self.extra.wait.is_some() {
                                "仅有登录页或托盘图标时，请先打开聊天主窗口"
                            } else {
                                "只接入聊天主窗口，登录、会议和文档保持独立"
                            },
                            l,
                            y + 346,
                            384,
                            12,
                            muted,
                            false,
                        );
                        cv.btn(Refresh, "刷新发现", l, b - 60, 84, 38, 2);
                        if self.extra.wait.is_some() {
                            cv.btn(Back, "停止并返回", l + 276, b - 60, 108, 38, 0);
                        } else {
                            cv.btn(Back, "完成", l + 300, b - 60, 84, 38, 0);
                        }
                    }
                    let extra = if manage { self.items.len() } else { 0 };
                    let total = self.list.len() + extra;
                    let slots = if manage {
                        self.manage_slots()
                    } else {
                        self.add_slots()
                    };
                    self.offset = self.offset.min(total.saturating_sub(slots));
                    if total > slots {
                        let right = x + ww - 24;
                        let yy = if manage { y + 53 } else { b - 57 };
                        let x0 = if manage { right - 133 } else { l + 120 };
                        let to = (self.offset + slots).min(total);
                        let tag = format!("{}–{} / {}", self.offset + 1, to, total);
                        cv.label(&tag, x0 + 26, yy, 82, 28, 12, muted, false, true);
                        if self.offset > 0 {
                            cv.btn(Prev, "‹", x0, yy, 26, 28, 0)
                        }
                        if to < total {
                            cv.btn(Next, "›", x0 + 108, yy, 26, 28, 0)
                        }
                        let track = slots as i32 * 60 - 4;
                        let thumb = (track * slots as i32 / total as i32).max(14);
                        let pos = (track - thumb) * self.offset as i32 / (total - slots) as i32;
                        cv.panel(x + ww - 10, start + 2, 4, track, 2, line);
                        cv.panel(x + ww - 10, start + 2 + pos, 4, thumb, 2, muted);
                    }
                    if total == 0 {
                        cv.label(
                            if manage {
                                "还没有可管理的窗口，请先添加账号"
                            } else if self.extra.wait.is_some() {
                                "正在查找主窗口，打开后会自动接入"
                            } else if !self.items.is_empty() {
                                "当前没有其他可接入的聊天窗口"
                            } else {
                                "请先打开聊天主窗口，再点击「刷新发现」"
                            },
                            l,
                            start + 12,
                            ww - 48,
                            30,
                            13,
                            muted,
                            false,
                            true,
                        )
                    }
                    for i in self.offset..total.min(self.offset + slots) {
                        let top = start + (i - self.offset) as i32 * 60;
                        let attached = i < extra;
                        let j = i.saturating_sub(extra);
                        let c = if attached {
                            &self.items[i].c
                        } else {
                            &self.list[j]
                        };
                        let failed = !attached && self.extra.failed.contains_key(&c.identity());
                        let admin = !attached && self.extra.elevated.contains(&c.identity());
                        cv.logo(c.kind, l, top + 15, 28);
                        let title = if attached {
                            self.account(i)
                        } else {
                            c.name.clone()
                        };
                        let info_width = if attached { ww - 162 } else { ww - 222 };
                        cv.text(&title, l + 38, top + 3, info_width, 14, fg, true);
                        cv.text(
                            &format!(
                                "{} · PID {} · {}",
                                c.platform(),
                                c.pid,
                                if attached {
                                    "已接入"
                                } else if failed {
                                    "接入失败"
                                } else if admin {
                                    "需管理员"
                                } else {
                                    "独立窗口"
                                }
                            ),
                            l + 38,
                            top + 27,
                            info_width,
                            12,
                            if admin || failed {
                                if dark {
                                    0xffcc80
                                } else {
                                    0x935515
                                }
                            } else {
                                muted
                            },
                            false,
                        );
                        if !attached {
                            cv.btn(Locate(j), "定位", x + ww - 153, top + 13, 54, 32, 4)
                        }
                        cv.btn(
                            if attached { Detach(i) } else { Attach(j) },
                            if attached {
                                "弹出"
                            } else if failed {
                                "重试"
                            } else if admin {
                                "提权"
                            } else {
                                "接入"
                            },
                            x + ww - 88,
                            top + 13,
                            64,
                            32,
                            if failed { 1 } else { 0 },
                        );
                        cv.panel(l, top + 59, ww - 48, 1, 0, line)
                    }
                }
                4 => {
                    let i = self.extra.index;
                    if let Some(v) = self.items.get(i) {
                        cv.text(&self.account(i), x + 12, y + 9, 164, 14, fg, false);
                        cv.text(
                            &if self.account_shortcut(i) != 0 {
                                shortcuts::label(self.account_shortcut(i))
                            } else {
                                format!("{} · 已接入", v.c.platform())
                            },
                            x + 12,
                            y + 30,
                            164,
                            12,
                            muted,
                            false,
                        );
                        for (j, (a, t)) in [
                            (Select(i), "切换到此账号"),
                            (Edit(i), "修改备注与标识"),
                            (Pin(i), "移到首位"),
                            (Detach(i), "弹出窗口"),
                        ]
                        .iter()
                        .enumerate()
                        {
                            let top = y + 62 + j as i32 * 36 + if j == 3 { 9 } else { 0 };
                            if self.hover == Some(*a) {
                                cv.panel(x + 4, top, 180, 35, 6, soft)
                            }
                            let paths: &[&[(i32, i32)]] = match j {
                                0 => &[
                                    &[(-7, -6), (7, -6), (7, 6), (-7, 6), (-7, -6)],
                                    &[(-2, -6), (-2, 6)],
                                ],
                                1 => &[
                                    &[(-6, 6), (-5, 2), (3, -6), (6, -3), (-2, 5), (-6, 6)],
                                    &[(1, -4), (4, -1)],
                                ],
                                2 => &[
                                    &[(-6, -6), (6, -6)],
                                    &[(-5, 2), (0, -3), (5, 2)],
                                    &[(0, -3), (0, 7)],
                                ],
                                _ => &[
                                    &[(-1, -5), (-6, -5), (-6, 6), (5, 6), (5, 1)],
                                    &[(0, 0), (6, -6)],
                                    &[(1, -6), (6, -6), (6, -1)],
                                ],
                            };
                            shapes::stroke(dc, (x + 20, top + 17), d, fg, 1.35, paths);
                            cv.text(t, x + 38, top + 5, 140, 14, fg, false);
                            cv.hit(*a, x + 4, top, 180, 35)
                        }
                        for yy in [61, 174] {
                            cv.panel(x + 12, y + yy, 164, 1, 0, line)
                        }
                    }
                }
                _ => {
                    cv.text("账号备注", l, y + 60, 300, 14, fg, false);
                    cv.panel(l, y + 87, 282, 42, 12, accent);
                    cv.panel(l + 2, y + 89, 278, 38, 11, side);
                    let draft = self.draft_name();
                    cv.panel(l + 302, y + 84, 48, 48, 24, soft);
                    self.account_artwork(
                        &cv,
                        self.extra.index,
                        &self.extra.note,
                        &draft,
                        (l + 326, y + 108),
                    );
                    if self.extra.edit.is_null() {
                        cv.text(
                            self.extra.note["name"].as_str().unwrap_or(""),
                            l + 12,
                            y + 95,
                            258,
                            15,
                            fg,
                            false,
                        )
                    }
                    cv.text(
                        "最多 16 个字符，留空或点「恢复默认编号」",
                        l,
                        y + 130,
                        352,
                        12,
                        muted,
                        false,
                    );
                    cv.text("侧栏标识", l, y + 154, 320, 14, fg, false);
                    let mo = self.extra.note["mode"].as_u64().unwrap_or(0);
                    for (i, n) in ["使用头像", "备注首字", "本地头像"].iter().enumerate()
                    {
                        let xx = l + i as i32 * 108;
                        if i as u64 == mo {
                            cv.panel(xx, y + 187, 14, 14, 7, accent);
                            cv.panel(xx + 4, y + 191, 6, 6, 3, card);
                        } else {
                            cv.panel(xx, y + 187, 14, 14, 7, muted);
                            cv.panel(xx + 1, y + 188, 12, 12, 6, card);
                        }
                        cv.text(n, xx + 20, y + 181, 88, 14, fg, false);
                        cv.hit(Avatar(i as u8), xx, y + 179, 108, 30)
                    }
                    for (i, col) in COLORS.iter().enumerate() {
                        let xx = l + i as i32 * 36;
                        if i == self.extra.note["color"]
                            .as_u64()
                            .unwrap_or((self.extra.index + 1) as u64)
                            as usize
                            % COLORS.len()
                        {
                            cv.panel(xx - 3, y + 220, 30, 30, 15, accent)
                        }
                        cv.panel(xx, y + 223, 24, 24, 12, *col);
                        cv.hit(Color(i), xx - 3, y + 220, 30, 30)
                    }
                    cv.btn(
                        Pick,
                        if self.extra.note["path"].is_string() {
                            "更换本地头像"
                        } else {
                            "选择本地头像"
                        },
                        l + 222,
                        y + 218,
                        130,
                        34,
                        0,
                    );
                    cv.text(
                        match mo {
                            1 => "填写备注后显示首字，留空时显示默认编号",
                            2 if self.extra.note["path"].is_string() => {
                                "本地头像将居中裁剪，原始文件保持不变"
                            }
                            2 => "请选择 PNG、JPEG 或 BMP 图片",
                            _ => "获取不到本人头像时，将使用默认编号",
                        },
                        l,
                        y + 265,
                        350,
                        12,
                        muted,
                        false,
                    );
                    cv.text("呼出快捷键", l, y + 298, 110, 14, fg, false);
                    cv.btn(Hotkey, &self.hot_label(), l + 115, y + 294, 200, 32, 0);
                    cv.btn(ClearKey, "×", l + 318, y + 294, 34, 32, 0);
                    cv.text(
                        if self.extra.record {
                            "按下组合键，Esc 取消，退格键清除"
                        } else if self
                            .extra
                            .keys
                            .get(self.extra.index)
                            .is_some_and(|k| k.starts_with('~'))
                        {
                            "账号身份未确认，修改暂时只对本窗口生效"
                        } else if self
                            .extra
                            .keys
                            .get(self.extra.index)
                            .is_some_and(|k| k.contains('-'))
                        {
                            "按接入顺序记忆，任意界面直达，再按收起"
                        } else {
                            "任意界面直达此账号，再按收起"
                        },
                        l,
                        y + 329,
                        350,
                        12,
                        muted,
                        false,
                    );
                    cv.btn(DefaultNote, "恢复默认编号", l, y + 398, 112, 38, 2);
                    cv.btn(Back, "取消", l + 170, y + 398, 84, 38, 0);
                    cv.btn(SaveNote, "保存", l + 264, y + 398, 88, 38, 1);
                }
            }
            if !self.status.is_empty() {
                let message_y = match self.page {
                    1 => y + 54,
                    2 => b - 94,
                    _ => b - 84,
                };
                let available =
                    if self.page == 1 && self.list.len() + self.items.len() > self.manage_slots() {
                        ww - 190
                    } else {
                        ww - 48
                    };
                cv.panel(l, message_y, available, 24, 7, card);
                cv.label(
                    &self.status,
                    l,
                    message_y,
                    available,
                    24,
                    12,
                    accent,
                    false,
                    true,
                )
            }
        } else if !self.status.is_empty() && self.items.is_empty() {
            // A compact rail cannot fit a diagnostic. Use the unobstructed
            // welcome area instead of painting over the add-account action.
            let left = (width + sw) / 2 - 220;
            cv.panel(left, height / 2 + 136, 440, 36, 12, soft);
            cv.label(
                &self.status,
                left + 8,
                height / 2 + 136,
                424,
                36,
                13,
                accent,
                false,
                true,
            );
        } else if !self.status.is_empty() {
            cv.label(
                &self.status,
                16,
                height - 167,
                sw - 32,
                28,
                12,
                accent,
                false,
                true,
            )
        }
        if let Some(a) = self.extra.focus {
            if let Some((r, _)) = cv.hits.iter().rev().find(|(_, k)| *k == a) {
                let mut r = *r;
                InflateRect(&mut r, -2, -2);
                let brush = CreateSolidBrush(accent.swap_bytes() >> 8);
                FrameRect(dc, &r, brush);
                DeleteObject(brush);
            }
        }
        self.hits = cv.hits;
        if let Some(slide) = self.extra.slide.as_ref() {
            if self.items.is_empty() {
                self.extra
                    .motion
                    .slide_welcome(target, sw * d / 96, r.right, r.bottom, d);
            }
            let ok = BitBlt(target, 0, 0, slide.band_width, r.bottom, dc, 0, 0, SRCCOPY) != 0;
            if let Some(top) = self.work_top(r.right - sw * d / 96, d) {
                top.paint(target, sw * d / 96, r.right - sw * d / 96, Some(frame_bg));
            }
            ReleaseDC(self.h, target);
            if !ok {
                self.layout(false);
            }
            return;
        }
        if let Some(parts) = split {
            let ok = self.present_split(parts, target, frame_bg);
            ReleaseDC(self.h, target);
            if !ok {
                self.paint_on(false, false);
            }
            return;
        }
        // Cache only the plain caption. Stretching a painted WeCom list
        // segment would spread its colour into the chat area during resize.
        self.remember_surface(dc, r.right, r.bottom, d, frame_bg);
        if self.page == 0 || !self.extra.surface.sheet.is_null() {
            if let Some(top) = self.work_top(r.right - sw * d / 96, d) {
                top.paint(dc, sw * d / 96, r.right - sw * d / 96, None);
            }
        }
        self.draw_surface(dc);
        BitBlt(target, 0, 0, r.right, r.bottom, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        #[cfg(test)]
        if let Some(path) = self.extra.preview.take() {
            tests::output_panel(bmp, &path)
        }
        DeleteObject(bmp);
        DeleteDC(dc);
        ReleaseDC(self.h, target);
    }
}
