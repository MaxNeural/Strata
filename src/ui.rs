use super::*;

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
        let over = self.hover == Some(a) && a != Action::Back;
        if mode <= 1 || over {
            self.panel(
                x,
                y,
                w,
                h,
                h / 2,
                if mode == 1 {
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
                3 => 0xf18c9a,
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
        self.text(title, x, y, 310, 14, self.fg, false);
        self.text(sub, x, y + 21, 345, 12, muted, false);
        self.panel(
            x + 354,
            y + 11,
            38,
            23,
            12,
            if on { self.accent } else { 0x757575 },
        );
        self.panel(
            x + 357 + if on { 15 } else { 0 },
            y + 14,
            17,
            17,
            9,
            if on { self.side } else { 0xe3e3e3 },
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
    pub unsafe fn dark(&self) -> bool {
        let mode = self.cfg["theme"].as_u64().unwrap_or(2) % 3;
        mode == 2
            || mode == 0
                && reg_dword(
                    r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                    "AppsUseLightTheme",
                ) == 0
    }
    pub unsafe fn paint_fly(&self) {
        let f = &self.extra.fly;
        if f.window.is_null() {
            return;
        }
        let dc = GetDC(f.window);
        if dc.is_null() {
            return;
        }
        self.paint_fly_dc(dc);
        ReleaseDC(f.window, dc);
    }
    pub unsafe fn paint_fly_dc(&self, dc: HDC) {
        let f = &self.extra.fly;
        let dark = self.dark();
        let (fg, bg, soft, line) = if dark {
            (0xf4f5f7, 0x262629, 0x3b3d43, 0x414246)
        } else {
            (0x222329, 0xffffff, 0xedf2fe, 0xdfe2e9)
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
            accent: 0x456dda,
            hover: None,
            hits: vec![],
        };
        let height = f.cap as i32 * 44 + 12;
        cv.panel(0, 0, 238, height, 12, line);
        cv.panel(1, 1, 236, height - 2, 11, bg);
        for (j, i) in f
            .rows
            .iter()
            .copied()
            .enumerate()
            .skip(f.offset)
            .take(f.cap)
        {
            let Some(v) = self.items.get(i) else { continue };
            let y = 6 + 44 * (j - f.offset) as i32;
            if f.hover == Some(j) {
                cv.panel(6, y, 226, 44, 9, soft)
            }
            let note = &self.cfg["notes"][&self.extra.keys[i]];
            let rect = cv.rect(15, y + 8, 28, 28);
            match note["mode"].as_u64().unwrap_or(0) {
                1 => {
                    let color =
                        COLORS[note["color"].as_u64().unwrap_or((i + 1) as u64) as usize % 6];
                    let initial = note["name"]
                        .as_str()
                        .and_then(|s| s.chars().next())
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| format!("{:02}", self.number(i)));
                    cv.panel(15, y + 8, 28, 28, 14, color);
                    cv.label(&initial, 15, y + 8, 28, 28, 13, 0xffffff, true, true);
                }
                2 if note["path"]
                    .as_str()
                    .is_some_and(|p| self.extra.local_images.draw(dc, p, rect)) => {}
                0 if avatar::account(dc, &v.avatar, rect) => {}
                _ => cv.logo(v.c.kind, 15, y + 8, 28),
            }
            cv.label(&self.account(i), 52, y, 112, 44, 14, fg, false, false);
            let label = self.amount(i);
            let w = if v.watch.unknown {
                56
            } else if label.len() > 2 {
                39
            } else {
                28
            };
            cv.panel(221 - w, y + 11, w, 22, 11, 0xd91a42);
            cv.label(&label, 221 - w, y + 11, w, 22, 12, 0xffffff, true, true);
        }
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
        let (dc, bmp, old) = if let Some(s) = self.extra.slide.as_ref() {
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
        let mode = self.cfg["theme"].as_u64().unwrap_or(2) % 3;
        let dark = self
            .extra
            .slide
            .as_ref()
            .map_or_else(|| self.dark(), |s| s.dark);
        let [fg, muted, bg, side, line, soft, accent, card, outer] = if dark {
            [
                0xf5f5f5, 0xc5c5c5, 0x1b1b1b, 0x292929, 0x393939, 0x224440, 0x76dfcf, 0x242424,
                0x101010,
            ]
        } else {
            [
                0x222327, 0x616468, 0xffffff, 0xf5f5f6, 0xe3e3e3, 0xdff2ee, 0x007a72, 0xffffff,
                0xeceef3,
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
        let frame_bg = if self.page == 0 { title_bg } else { bg };
        if !rail_only {
            // Between the two rounded ends each row of the empty panel
            // is identical. Shade a short strip once, then extend only its
            // flat middle. Icons, avatars and glyphs are drawn afterwards.
            let panel_height = if self.extra.slide.is_some() {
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
            if !shapes::rounded(dc, content, 14 * d / 96, frame_bg, 255) {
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
            if let Some(slide) = &self.extra.slide {
                let half = bottom / 2;
                let end = r.bottom - (bottom - half);
                if bottom < r.bottom
                    && (BitBlt(
                        dc,
                        0,
                        end,
                        slide.band_width,
                        bottom - half,
                        dc,
                        0,
                        half,
                        SRCCOPY,
                    ) == 0
                        || StretchBlt(
                            dc,
                            0,
                            half,
                            slide.band_width,
                            end - half,
                            dc,
                            0,
                            half - 1,
                            slide.band_width,
                            1,
                            SRCCOPY,
                        ) == 0)
                {
                    ReleaseDC(self.h, target);
                    self.layout(false);
                    return;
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
                saved.key == make_key(slot, i, item)
                    && (saved.last == visible_badge(item) || saved.restore(dc))
            });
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
            if patch {
                let saved = &mut self.extra.badge_backgrounds[slot];
                let value = visible_badge(item);
                if value != saved.last {
                    cv.account_badge(item, x, y, compact);
                    dirty.push(saved.rect);
                    saved.last = value;
                }
                continue;
            }
            let a = Select(i);
            let active = i == self.selected;
            let row_bg = if active {
                sidebar::tint(sw, rail_bg, line)
            } else if self.hover == Some(a) {
                soft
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
                let kind = note["mode"].as_u64().unwrap_or(0);
                if active {
                    cv.panel(x - 3, y + 7, 46, 46, 23, accent)
                }
                let custom = kind == 2
                    && note["path"].as_str().is_some_and(|p| {
                        self.extra
                            .local_images
                            .draw(dc, p, cv.rect(x, y + 10, 40, 40))
                    });
                if !custom
                    && !(kind == 0 && avatar::account(dc, &item.avatar, cv.rect(x, y + 10, 40, 40)))
                {
                    let color =
                        COLORS[note["color"].as_u64().unwrap_or((i + 1) as u64) as usize % 6];
                    cv.panel(x, y + 10, 40, 40, 20, color);
                    let tag = if kind == 1 && note["name"].as_str().is_some_and(|s| !s.is_empty()) {
                        name.chars().take(1).collect()
                    } else {
                        format!("{:02}", self.number(i))
                    };
                    cv.label(&tag, x, y + 10, 40, 40, 15, 0xffffff, true, true);
                }
                cv.panel(
                    x + 25,
                    y + 34,
                    18,
                    18,
                    9,
                    if dark { side } else { 0xffffff },
                );
                cv.logo(item.c.kind, x + 26, y + 35, 16);
            }
            let stale = item.watch.stale;
            if cacheable {
                if let Some(saved) = BadgeBackground::capture(
                    dc,
                    cv.rect(x + 13, y + 3, 36, 22),
                    key,
                    visible_badge(item),
                ) {
                    self.extra.badge_backgrounds.push(saved);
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
            SelectObject(dc, old);
            DeleteObject(bmp);
            DeleteDC(dc);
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
        shapes::ring(dc, cv.rect(xx + 1, y + 11, 38, 38), d, 0x929399);
        shapes::stroke(
            dc,
            (xx + 20, y + 30),
            d,
            muted,
            1.6,
            &[&[(-6, 0), (6, 0)], &[(0, -6), (0, 6)]],
        );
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
        if releases::configured() && self.extra.updates.available() {
            cv.panel(sidebar::between(sw, 52, 98), height - 62, 8, 8, 4, 0xe62b49)
        }
        cv.panel(26, height - 77, sw - 52, 1, 0, line);
        let cap_height = chrome::BUTTON_HEIGHT;
        for (i, act) in [Min, Max, Close].iter().enumerate() {
            let x = width - 108 + i as i32 * 36;
            let over = self.hover == Some(*act);
            let is_dark = (title_bg >> 8 & 255) < 128;
            if over {
                cv.panel(
                    x,
                    0,
                    36,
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
            shapes::stroke(dc, (x + 18, cap_height / 2), d, col, 1.15, path);
            cv.hit(*act, x, 0, 36, cap_height);
        }
        if self.items.is_empty() && self.page == 0 {
            let cx = (width + sw) / 2;
            let cy = height / 2;
            cv.label(
                "添加第一个窗口",
                cx - 230,
                cy - 104,
                460,
                48,
                30,
                fg,
                true,
                true,
            );
            cv.label(
                "选择微信、企业微信或钉钉，集中管理已登录的窗口。",
                cx - 252,
                cy - 49,
                504,
                30,
                14,
                muted,
                false,
                true,
            );
            let count = self.list.iter().filter(|c| c.kind < 5).count();
            if count > 0 {
                cv.btn(
                    Bulk,
                    &format!("一键接入 ({count})"),
                    cx - 144,
                    cy + 9,
                    138,
                    40,
                    1,
                );
                cv.btn(Launch, "＋  添加账号", cx + 6, cy + 9, 138, 40, 0);
            } else {
                cv.btn(Launch, "＋  添加账号", cx - 69, cy + 9, 138, 40, 1);
                cv.btn(Refresh, "重新查找窗口", cx - 66, cy + 63, 132, 34, 2);
            }
        }
        if self.page != 0 {
            cv.hits.clear();
            cv.hit(Back, 0, 0, width, height);
            let tint = CreateCompatibleDC(dc);
            let pix = CreateCompatibleBitmap(dc, 1, 1);
            let prev = SelectObject(tint, pix);
            SetPixel(tint, 0, 0, 0);
            if self.page != 4 {
                AlphaBlend(
                    dc,
                    0,
                    0,
                    r.right,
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
            cv.panel(x, y, ww, hh, 10, card);
            cv.hit(Inert, x, y, ww, hh);
            let l = x + 24;
            let b = y + hh;
            if self.page != 4 {
                cv.text(
                    ["", "窗口管理", "设置", "添加账号", "", "修改备注与标识"][self.page as usize],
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
                2 => {
                    cv.panel(l, y + 62, 392, 36, 11, side);
                    for (i, t) in ["通用", "窗口与键位", "关于"].iter().enumerate() {
                        let xx = l + 4 + i as i32 * 128;
                        if self.extra.tab == i as u8 {
                            cv.panel(xx, y + 65, 128, 30, 9, soft)
                        }
                        cv.label(t, xx, y + 65, 128, 30, 14, fg, false, true);
                        cv.hit(Tab(i as u8), xx, y + 65, 128, 30)
                    }
                    match self.extra.tab {
                        0 => {
                            cv.text("颜色模式", l, y + 113, 220, 14, fg, false);
                            for (i, t) in ["跟随系统", "浅色", "深色"].iter().enumerate() {
                                let xx = l + i as i32 * 134;
                                let chosen = mode == i as u64;
                                cv.panel(
                                    xx,
                                    y + 144,
                                    124,
                                    68,
                                    14,
                                    if chosen { accent } else { side },
                                );
                                if chosen {
                                    cv.panel(xx + 1, y + 145, 122, 66, 13, soft)
                                }
                                let c = if chosen { accent } else { fg };
                                if i == 0 {
                                    shapes::stroke(
                                        dc,
                                        (xx + 62, y + 163),
                                        d,
                                        c,
                                        1.4,
                                        &[
                                            &[(-8, -6), (8, -6), (8, 5), (-8, 5), (-8, -6)],
                                            &[(0, 5), (0, 8)],
                                            &[(-4, 8), (4, 8)],
                                        ],
                                    );
                                } else {
                                    cv.label(
                                        if i == 1 { "☼" } else { "☾" },
                                        xx,
                                        y + 151,
                                        124,
                                        24,
                                        20,
                                        c,
                                        false,
                                        true,
                                    );
                                }
                                cv.label(t, xx, y + 178, 124, 29, 14, c, false, true);
                                cv.hit(Theme(i as u8), xx, y + 144, 124, 68)
                            }
                            cv.row(
                                l,
                                y + 238,
                                "展开账号侧栏",
                                "显示备注、平台与窗口状态",
                                Collapse,
                                !compact,
                                muted,
                            );
                            cv.row(
                                l,
                                y + 296,
                                "开机自动启动",
                                "登录 Windows 时自动打开 Strata",
                                Startup,
                                self.on("startup"),
                                muted,
                            );
                            cv.row(
                                l,
                                y + 351,
                                "未读消息检测",
                                "在本机识别客户端角标",
                                Unread,
                                self.on("badge"),
                                muted,
                            );
                        }
                        1 => {
                            cv.row(
                                l,
                                y + 115,
                                "启动时自动接入候选窗口",
                                "打开或开机自启时一次性接入已有应用窗口",
                                Auto,
                                self.on("auto"),
                                muted,
                            );
                            cv.row(
                                l,
                                y + 174,
                                "屏蔽客户端 Esc 键",
                                "输入法开启时放行，关闭后误按可能收起窗口",
                                Guard,
                                self.on("guard"),
                                muted,
                            );
                            cv.text("显示 / 隐藏快捷键", l, y + 233, 220, 14, fg, false);
                            cv.text(
                                if self.extra.record {
                                    "退格清除，Esc 取消"
                                } else {
                                    "任意界面一键呼出或收起至托盘"
                                },
                                l,
                                y + 255,
                                223,
                                12,
                                muted,
                                false,
                            );
                            cv.btn(Hotkey, &self.hot_label(), l + 200, y + 242, 158, 30, 0);
                            cv.btn(ClearKey, "×", l + 362, y + 242, 30, 30, 0);
                            cv.panel(l, y + 284, 392, 1, 0, line);
                            cv.row(
                                l,
                                y + 292,
                                "关闭时收至托盘",
                                "关闭主窗口后保持客户端接入",
                                HideClose,
                                self.on("hide"),
                                muted,
                            );
                            cv.row(
                                l,
                                y + 351,
                                "合并托盘图标",
                                "接入后隐藏可恢复的客户端图标",
                                CombineTray,
                                self.on("combine_tray"),
                                muted,
                            );
                        }
                        _ => {
                            cv.panel(l, y + 116, 392, 82, 14, side);
                            let brand = cv.rect(l + 16, y + 137, 40, 40);
                            let icon_shown = !self.icon.is_null()
                                && DrawIconEx(
                                    dc,
                                    brand.left,
                                    brand.top,
                                    self.icon,
                                    brand.right - brand.left,
                                    brand.bottom - brand.top,
                                    0,
                                    null_mut(),
                                    DI_NORMAL,
                                ) != 0;
                            let start = l + if icon_shown { 68 } else { 16 };
                            cv.text(
                                concat!("Strata v", env!("CARGO_PKG_VERSION")),
                                start,
                                y + 133,
                                224,
                                17,
                                fg,
                                true,
                            );
                            cv.text("Windows x64", start, y + 156, 222, 12, muted, false);
                            cv.panel(l + 314, y + 143, 62, 28, 14, soft);
                            cv.label("正式版", l + 314, y + 143, 62, 28, 13, accent, true, true);

                            let updates = &self.extra.updates;
                            if releases::configured() {
                                cv.row(
                                    l,
                                    y + 206,
                                    "自动检查更新",
                                    "启动 30 秒后检查，之后每小时检查一次",
                                    Updates,
                                    self.on("updates"),
                                    muted,
                                );
                                let again = !updates.running() && updates.available();
                                let detail = if updates.message.is_empty() {
                                    "检查 Strata 新版本"
                                } else {
                                    &updates.message
                                };
                                cv.text(
                                    detail,
                                    l,
                                    y + 269,
                                    if again { 192 } else { 286 },
                                    13,
                                    muted,
                                    false,
                                );
                                if again {
                                    cv.btn(Recheck, "重新检查", l + 196, y + 267, 90, 30, 4)
                                }
                                cv.btn(Check, updates.label(), l + 292, y + 267, 100, 30, 1);
                                cv.btn(LocalUpdate, "本地升级", l + 292, y + 318, 100, 30, 2);
                                cv.panel(l, y + 309, 392, 1, 0, line);
                            } else {
                                cv.text("版本更新", l, y + 218, 260, 14, fg, false);
                                cv.text(
                                    "升级文件与 .sha256 校验文件需在同一目录",
                                    l,
                                    y + 240,
                                    286,
                                    12,
                                    muted,
                                    false,
                                );
                                cv.btn(LocalUpdate, "本地升级", l + 292, y + 225, 100, 32, 1);
                                cv.panel(l, y + 282, 392, 1, 0, line);
                                cv.text("设置存储", l, y + 298, 300, 14, fg, false);
                            }
                            cv.text(
                                "设置仅保存在本机，不含聊天内容。",
                                l,
                                y + 322,
                                284,
                                12,
                                muted,
                                false,
                            );
                            cv.text(
                                r"%APPDATA%\Strata\settings.json",
                                l,
                                y + 344,
                                390,
                                12,
                                muted,
                                false,
                            );
                        }
                    }
                    if self.extra.tab != 0 {
                        cv.panel(l, y + 404, 392, 1, 0, line);
                    }
                    cv.btn(Quit, "退出应用", l, b - 54, 88, 34, 3);
                    cv.btn(Manage, "窗口管理", l + 96, b - 54, 88, 34, 2);
                    cv.btn(Back, "完成", l + 300, b - 54, 92, 34, 1);
                }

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
                            385,
                            13,
                            muted,
                            false,
                        );
                        for (row, i) in PLATFORMS.into_iter().enumerate() {
                            let s = APPS[i].0;
                            let xx = l;
                            let yy = y + 92 + row as i32 * 58;
                            cv.panel(
                                xx,
                                yy,
                                384,
                                48,
                                12,
                                if self.hover == Some(Platform(i)) {
                                    soft
                                } else {
                                    side
                                },
                            );
                            cv.logo(i, xx + 16, yy + 12, 24);
                            cv.text(s, xx + 50, yy + 11, 130, 14, fg, false);
                            let count = self.list.iter().filter(|c| c.kind == i).count();
                            let hint = if self
                                .extra
                                .wait
                                .is_some_and(|(k, t)| k == i && t.elapsed().as_secs() >= 8)
                            {
                                "重新检测并重试 →".into()
                            } else if count > 1 {
                                format!("{count} 个窗口 · 选择")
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
                            cv.text(&hint, xx + 235, yy + 12, 143, 12, muted, false);
                            cv.hit(Platform(i), xx, yy, 384, 48)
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
                        cv.text("已发现的独立窗口", l, y + 315, 256, 14, fg, false);
                        if self.list.iter().any(|c| c.kind < 5) {
                            cv.btn(Bulk, "一键接入", l + 284, y + 312, 100, 32, 2)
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
                        cv.btn(Back, "完成", l + 300, b - 60, 84, 38, 0);
                    }
                    let extra = if manage { self.items.len() } else { 0 };
                    let total = self.list.len() + extra;
                    let slots = if manage {
                        self.manage_slots()
                    } else {
                        ((hh - 460) / 60).max(1) as usize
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
                                "未发现窗口，可点「刷新列表」或「添加账号」"
                            } else {
                                "暂无待接入窗口，启动登录后自动接入或点「刷新发现」。"
                            },
                            l,
                            start + if manage { 10 } else { 48 },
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
                        cv.text(&title, l + 38, top + 3, ww - 219, 14, fg, false);
                        cv.text(
                            &format!(
                                "{} · {} · PID {}",
                                c.platform(),
                                if attached {
                                    "已接入"
                                } else if failed {
                                    "接入失败"
                                } else if admin {
                                    "需管理员"
                                } else {
                                    "独立窗口"
                                },
                                c.pid
                            ),
                            l + 38,
                            top + 27,
                            ww - 196,
                            12,
                            muted,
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
                            } else {
                                "接入"
                            },
                            x + ww - 88,
                            top + 13,
                            64,
                            32,
                            0,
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
                    cv.panel(l, y + 87, 352, 42, 12, accent);
                    cv.panel(l + 2, y + 89, 348, 38, 11, side);
                    if self.extra.edit.is_null() {
                        cv.text(
                            self.extra.note["name"].as_str().unwrap_or(""),
                            l + 12,
                            y + 95,
                            328,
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
                        if i as u64 == self.extra.note["color"].as_u64().unwrap_or(1) {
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
                    2 if self.extra.tab == 0 => y + 211,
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
        if preparing {
            ReleaseDC(self.h, target);
            return;
        }
        self.hits = cv.hits;
        if let Some(slide) = self.extra.slide.as_ref() {
            if self.items.is_empty() {
                self.extra
                    .motion
                    .slide_welcome(target, sw * d / 96, r.right, r.bottom, d);
            }
            let ok = BitBlt(target, 0, 0, slide.band_width, r.bottom, dc, 0, 0, SRCCOPY) != 0;
            ReleaseDC(self.h, target);
            if !ok {
                self.layout(false);
            }
            return;
        }
        self.draw_surface(dc);
        self.remember_surface(dc, r.right, r.bottom, d, frame_bg);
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
