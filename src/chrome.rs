//! Shared geometry for caption cutouts, painted buttons and color probes.
//! Only sample actual title pixels from the selected client's own DC.
use super::*;
use std::time::{Duration, Instant};

pub const BUTTON_HEIGHT: i32 = 28;
pub const WECHAT_TITLE: i32 = 32;
pub const BUTTON_WIDTH: i32 = 36;
pub const BUTTONS: i32 = 3 * BUTTON_WIDTH;
const LEGACY_TOP: i32 = 8;
const PROFILE: *const u16 = windows_sys::core::w!("Strata.CaptionProfile");

// Only the window *class* selects the interaction contract. Never infer
// where to swallow a pointer from colours or a title containing user text.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Profile {
    #[default]
    Shell = 0,
    WeChat = 1,
    WeCom = 2,
    Ding = 3,
    LegacyWork = 4,
    LegacyDing = 5,
}
impl Profile {
    pub fn identify(kind: usize, class: &str) -> Self {
        match kind {
            0 => Self::WeChat,
            4 if class.eq_ignore_ascii_case("WeWorkWindow") => Self::WeCom,
            3 if class.eq_ignore_ascii_case("StandardFrame_DingTalk") => Self::Ding,
            4 => Self::LegacyWork,
            3 => Self::LegacyDing,
            _ => Self::Shell,
        }
    }
    pub unsafe fn for_client(c: &Candidate) -> Self {
        #[cfg(test)]
        if c.exe == "test" {
            return match c.kind {
                3 => Self::Ding,
                4 => Self::WeCom,
                _ => Self::identify(c.kind, ""),
            };
        }
        Self::identify(c.kind, &detect::class(c.h))
    }
    pub unsafe fn publish(self, h: HWND) {
        if self == Self::Shell {
            RemovePropW(h, PROFILE);
        } else {
            SetPropW(h, PROFILE, self as usize as _);
        }
    }
    pub unsafe fn current(h: HWND) -> Self {
        match GetPropW(h, PROFILE) as usize {
            1 => Self::WeChat,
            2 => Self::WeCom,
            3 => Self::Ding,
            4 => Self::LegacyWork,
            5 => Self::LegacyDing,
            _ => Self::Shell,
        }
    }
    pub fn frame_top(self, dpi: i32) -> i32 {
        match self {
            Self::LegacyWork | Self::LegacyDing => BUTTON_HEIGHT * dpi / 96 - LEGACY_TOP * dpi / 96,
            Self::Shell => 24 * dpi / 96,
            _ => 0,
        }
    }
    pub fn button_height(self) -> i32 {
        if self == Self::Ding {
            40
        } else {
            BUTTON_HEIGHT
        }
    }
    pub fn fused(self) -> bool {
        matches!(self, Self::Ding | Self::WeCom)
    }
}

// All rectangles here are half-open, in visible host pixels relative to
// the embedded pane. Conversion to the child's DPI happens in Hosted::clip
// exactly once. Strata may compress its sidebar on small work areas; native
// toolbar controls continue to use the monitor scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Title {
    width: i32,
    dpi: i32,
    screen: i32,
    zoomed: bool,
    profile: Profile,
}

impl Title {
    pub fn new(profile: Profile, width: i32, dpi: i32, screen: i32, zoomed: bool) -> Self {
        Self {
            width: width.max(0),
            dpi: dpi.clamp(64, 480),
            screen: screen.max(dpi).clamp(64, 480),
            profile,
            zoomed,
        }
    }
    pub unsafe fn window(h: HWND, profile: Profile, width: i32, dpi: i32) -> Self {
        Self::new(
            profile,
            width,
            dpi,
            GetDpiForWindow(h) as i32,
            IsZoomed(h) != 0,
        )
    }
    fn px(&self, n: i32) -> i32 {
        n * self.dpi / 96
    }
    fn native(&self, n: i32) -> i32 {
        n * self.screen / 96
    }
    pub fn grip(&self) -> i32 {
        if self.zoomed {
            0
        } else {
            self.px(3).max(2)
        }
    }
    // [window buttons, resize strip, confirmed draggable empty space].
    // Never mask the WeCom photo, search or add control. The DingTalk
    // header has a history button to the left of the centred search box.
    pub fn holes(&self) -> [[i32; 4]; 3] {
        use Profile::*;
        let w = self.width;
        let (reserve, height, top) = match self.profile {
            WeCom => (self.native(116), self.native(28), self.grip()),
            Ding => (self.native(124), self.native(40), self.grip()),
            WeChat => (self.px(172), self.px(30), self.px(WECHAT_TITLE)),
            LegacyWork => (self.px(126), self.px(28), self.px(LEGACY_TOP)),
            LegacyDing | Shell => (self.px(156), self.px(30), self.px(LEGACY_TOP)),
        };
        let corner = (w - reserve.max(self.px(BUTTONS))).max(0);
        let (left, right, bottom) = match self.profile {
            WeCom => (
                self.native(496).max(w - self.native(410)),
                corner - self.native(14),
                self.native(22),
            ),
            Ding => (
                self.native(252),
                (w / 2 - self.native(164)).min(self.native(456)),
                self.native(34),
            ),
            _ => (0, 0, 0),
        };
        let drag = if right.min(corner) - left >= self.native(42) && bottom > top {
            [left, top, right.min(corner), bottom]
        } else {
            [0; 4]
        };
        [[corner, 0, w, height], [0, 0, w, top], drag]
    }
    pub fn draggable(&self, x: i32, y: i32) -> bool {
        if x < 0 || y < 0 || x >= self.width - self.px(BUTTONS) {
            return false;
        }
        if !self.profile.fused() {
            return y < self.px(
                if matches!(self.profile, Profile::LegacyWork | Profile::LegacyDing) {
                    BUTTON_HEIGHT
                } else {
                    WECHAT_TITLE
                },
            );
        }
        let [l, t, r, b] = self.holes()[2];
        x >= l && x < r && y >= t && y < b
    }
    fn exposed(&self, x: i32, y: i32) -> bool {
        let swatch = if self.profile == Profile::WeChat {
            (self.px(3)..self.px(10)).contains(&x) && (self.px(35)..=self.px(44)).contains(&y)
        } else if self.profile.fused() {
            // The toolbar surface above search, never the search field itself.
            (self.native(14)..self.width - self.native(16)).contains(&x)
                && (self.native(3)..=self.native(6)).contains(&y)
        } else {
            (self.px(20)..self.width - self.px(20)).contains(&x)
                && (self.px(10)..self.px(22)).contains(&y)
        };
        swatch
            && self
                .holes()
                .iter()
                .all(|&[l, t, r, b]| x < l || x >= r || y < t || y >= b)
    }
    fn sample(&self, mut read: impl FnMut(i32, i32) -> u32) -> Option<u32> {
        // The whole WeChat caption is now clipped. Its narrow solid rail
        // below the title has the same tint, left of the avatar.
        if self.profile == Profile::WeChat {
            let mut colors = [0u32; 9];
            let mut n = 0;
            for x in [4, 6, 8] {
                for y in [36, 38, 40] {
                    let (x, y) = (self.px(x), self.px(y));
                    if self.exposed(x, y) {
                        if let Some(value) = valid_color(read(x, y)) {
                            colors[n] = value;
                            n += 1;
                        }
                    }
                }
            }
            return majority(&colors[..n]);
        }
        // Prefer the native strip beside the reserved window buttons.
        let w = self.width;
        let end = self.holes()[0][0];
        if self.profile.fused() {
            let mut colors = [0u32; 8];
            let mut n = 0;
            // WeCom reserves a narrow sample lane next to the buttons.
            // DingTalk's search and call controls use another shade below it.
            for offset in [3, 6, 9, 12, 24, 36, 54, 72] {
                let (x, y) = (end - self.native(offset), self.native(4));
                if self.exposed(x, y) {
                    if let Some(rgb) = valid_color(read(x, y)) {
                        colors[n] = rgb;
                        n += 1;
                    }
                }
                if n >= 4 {
                    if let Some(value) = majority(&colors[..n]) {
                        return Some(value);
                    }
                }
            }
            return majority(&colors[..n]);
        }
        let xs = [
            end - self.px(9),
            end - self.px(18),
            end - self.px(28),
            w * 3 / 4 + self.px(10),
            w * 3 / 4 + self.px(23),
            w * 2 / 5 - self.px(12),
            w * 2 / 5 - self.px(25),
            w / 3,
        ];
        let mut colors = [0u32; 16];
        let mut n = 0;
        for (i, x) in xs.into_iter().enumerate() {
            for y in [self.px(14), self.px(17)] {
                if !self.exposed(x, y) {
                    continue;
                }
                let val = read(x, y);
                if let Some(rgb) = valid_color(val) {
                    colors[n] = rgb;
                    n += 1;
                }
            }
            if i == 4 {
                if let Some(color) = majority(&colors[..n]) {
                    return Some(color);
                }
            }
        }
        majority(&colors[..n])
    }
}

fn valid_color(bgr: u32) -> Option<u32> {
    if bgr == u32::MAX || bgr == 0 {
        return None;
    }
    let rgb = bgr.swap_bytes() >> 8;
    let [_, r, g, b] = rgb.to_be_bytes();
    (r.max(g).max(b) - r.min(g).min(b) < 48).then_some(rgb)
}
fn close(a: u32, b: u32) -> bool {
    [0, 8, 16]
        .into_iter()
        .all(|bit| ((a >> bit) & 255).abs_diff((b >> bit) & 255) <= 4)
}
fn majority(colors: &[u32]) -> Option<u32> {
    if colors.len() < 3 {
        return None;
    }
    let needed = 3.max(colors.len() / 2 + 1);
    colors
        .iter()
        .copied()
        .find(|&seed| colors.iter().filter(|&&color| close(seed, color)).count() >= needed)
}

// Only two solid background colours and their endpoints are retained.
// No screenshots, text or native controls enter the resize cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WorkTint {
    nav: u32,
    list: u32,
    nav_dip: i32,
    list_dip: i32,
}
impl WorkTint {
    fn sample(layout: Title, mut read: impl FnMut(i32, i32) -> u32) -> Option<Self> {
        if layout.profile != Profile::WeCom || layout.zoomed {
            return None;
        }
        let probe = |x: i32, read: &mut dyn FnMut(i32, i32) -> u32| {
            let p = (layout.native(x), layout.native(5));
            if !layout.exposed(p.0, p.1) {
                return None;
            }
            valid_color(read(p.0, p.1))
        };
        // The large and compact native navigation layouts differ in width.
        // Sample above the search field and away from the download glyph.
        let nav = probe(36, &mut read)?;
        let list = probe(218, &mut read)?;
        let compact = close(probe(110, &mut read)?, list) && !close(nav, list);
        let nav_dip = if compact { 64 } else { 160 };
        // If the list was resized, refine its seam from solid background
        // samples only. This is paint geometry, never a hit-test decision.
        let default_end = nav_dip + 240;
        let mut list_end = default_end;
        if let (Some(a), Some(b)) = (
            probe(default_end - 5, &mut read),
            probe(default_end + 5, &mut read),
        ) {
            if close(a, list) == close(b, list) {
                let (mut lo, mut hi) = if close(b, list) {
                    (default_end, 492)
                } else {
                    (218, default_end)
                };
                while hi - lo > 1 {
                    let mid = (lo + hi) / 2;
                    let Some(v) = probe(mid, &mut read) else {
                        break;
                    };
                    if close(v, list) {
                        lo = mid
                    } else {
                        hi = mid
                    }
                }
                if hi - lo == 1 && hi < 492 {
                    list_end = hi;
                }
            }
        }
        Some(Self {
            nav,
            list,
            nav_dip,
            list_dip: list_end,
        })
    }
    // Only the palette is cached across a maximize/restore or DPI change.
    // Project onto the current frame even before the first fresh sample.
    fn project(self, layout: Title) -> Option<WorkTop> {
        (layout.profile == Profile::WeCom && !layout.zoomed).then(|| WorkTop {
            nav: self.nav,
            list: self.list,
            nav_end: layout.native(self.nav_dip),
            list_end: layout.native(self.list_dip),
            reserved: layout.width - layout.holes()[0][0],
            grip: layout.grip(),
            radius: layout.px(14),
        })
    }
}
#[derive(Clone, Copy, Debug)]
pub struct WorkTop {
    nav: u32,
    list: u32,
    nav_end: i32,
    list_end: i32,
    reserved: i32,
    grip: i32,
    radius: i32,
}
impl WorkTop {
    pub unsafe fn paint(self, dc: HDC, left: i32, width: i32, slide_bg: Option<u32>) {
        let limit = left + width - self.reserved;
        let right = (left + self.list_end).min(limit);
        let split = (left + self.nav_end).min(right);
        if right <= left || self.grip <= 0 {
            return;
        }
        let brush = GetStockObject(DC_BRUSH) as HBRUSH;
        let old = SetDCBrushColor(dc, self.nav.swap_bytes() >> 8);
        // Stay inside the existing rounded corner, including at fractional scale.
        let r = self.radius as f64;
        for y in 0..self.grip {
            let dy = r - y as f64 - 0.5;
            let x = (r - (r * r - dy * dy).max(0.).sqrt()).ceil() as i32;
            if left + x < split {
                FillRect(
                    dc,
                    &RECT {
                        left: left + x,
                        right: split,
                        top: y,
                        bottom: y + 1,
                    },
                    brush,
                );
            }
        }
        SetDCBrushColor(dc, self.list.swap_bytes() >> 8);
        FillRect(
            dc,
            &RECT {
                left: split,
                right,
                top: 0,
                bottom: self.grip,
            },
            brush,
        );
        // A sidebar animation only blits the left band. Erase the previous
        // list tint in the exposed strip without touching the window buttons.
        if let Some(bg) = slide_bg.filter(|_| right < limit) {
            SetDCBrushColor(dc, bg.swap_bytes() >> 8);
            FillRect(
                dc,
                &RECT {
                    left: right,
                    right: limit,
                    top: 0,
                    bottom: self.grip,
                },
                brush,
            );
        }
        SetDCBrushColor(dc, old);
    }
}

#[derive(Default)]
pub struct Cache {
    pub profile: Profile,
    work_tint: Option<WorkTint>,
    color: Option<u32>,
    next: Option<Instant>,
    burst: u8,
    candidate: Option<u32>,
}
impl Cache {
    pub fn new(profile: Profile) -> Self {
        Self {
            profile,
            ..Default::default()
        }
    }
    pub fn retry(&mut self) {
        self.next = None;
        self.burst = 4;
        self.candidate = None;
    }
    #[cfg(all(test, feature = "live-check"))]
    pub(crate) fn fixture_surface(&mut self, dark: bool) {
        self.next = Some(Instant::now() + Duration::from_secs(60));
        self.color = Some(if dark { 0x2c3342 } else { 0xf5f7fa });
        self.work_tint = (self.profile == Profile::WeCom).then_some(WorkTint {
            nav: if dark { 0x253342 } else { 0xddebf7 },
            list: if dark { 0x222631 } else { 0xeff2f6 },
            nav_dip: 160,
            list_dip: 400,
        });
    }
    fn observe(&mut self, color: Option<u32>, now: Instant) -> bool {
        let before = self.color;
        if let Some(value) = color {
            if self.color.is_none_or(|old| close(old, value))
                || self.candidate.is_some_and(|c| close(c, value))
            {
                self.color = Some(value);
                self.candidate = None;
            } else {
                // Do not replace a stable tint with a single partial paint.
                self.candidate = Some(value);
            }
        }
        self.burst = self.burst.saturating_sub(1);
        let fast = self.burst > 0 || self.candidate.is_some() && color.is_some();
        self.next = Some(now + Duration::from_millis(if fast { 90 } else { 1050 }));
        before != self.color
    }
    pub fn color(&self) -> Option<u32> {
        self.color
    }
    fn observe_frame(&mut self, sample: Option<(u32, Option<WorkTint>)>, now: Instant) -> bool {
        let previous = self.color;
        let changed = self.observe(sample.map(|p| p.0), now);
        if let Some((rgb, tint)) = sample {
            // A partial paint, an occluded probe or maximization can hide the
            // left swatches. Keep them until the right swatch changes theme.
            if self.color == Some(rgb)
                && (tint.is_some() || previous.is_some_and(|old| !close(old, rgb)))
                && self.work_tint != tint
            {
                self.work_tint = tint;
                return true;
            }
        }
        changed
    }
}
impl App {
    pub unsafe fn work_top(&self, width: i32, dpi: i32) -> Option<WorkTop> {
        let c = &self.items.get(self.selected)?.chrome;
        c.work_tint?
            .project(Title::window(self.h, c.profile, width, dpi))
    }
    pub fn caption_profile(&self) -> Profile {
        self.items
            .get(self.selected)
            .map(|v| v.chrome.profile)
            .unwrap_or_default()
    }
    pub fn caption_background(&self, fallback: u32) -> u32 {
        self.items
            .get(self.selected)
            .filter(|v| supported(v.c.kind))
            .and_then(|v| v.chrome.color())
            .unwrap_or(fallback)
    }
    pub unsafe fn refresh_title(&mut self) -> bool {
        if self.page != 0
            || self.extra.motion.active
            || self.extra.slide.is_some()
            || self.extra.drag.is_some()
            || IsIconic(self.h) != 0
            || IsWindowVisible(self.h) == 0
        {
            return false;
        }
        let now = Instant::now();
        let Some(item) = self.items.get_mut(self.selected) else {
            return false;
        };
        if !supported(item.c.kind) || item.chrome.next.is_some_and(|at| now < at) {
            return false;
        }
        let sample = read_color(self.h, item);
        item.chrome.observe_frame(sample, now)
    }
}

unsafe fn read_color(main: HWND, item: &Hosted) -> Option<(u32, Option<WorkTint>)> {
    let h = item.c.h;
    let mut policy = 0;
    let mut r: RECT = zeroed();
    if !item.c.valid()
        || GetParent(h) != item.frame
        || GetParent(item.frame) != main
        || IsWindowVisible(h) == 0
        || IsIconic(h) != 0
        || GetWindowDisplayAffinity(h, &mut policy) != 0 && policy != 0
        || GetWindowDisplayAffinity(main, &mut policy) != 0 && policy != 0
        || GetClientRect(h, &mut r) == 0
        || r.right < 150
        || r.bottom < 60
    {
        return None;
    }
    let layout = Title::window(
        main,
        item.chrome.profile,
        r.right,
        placement::layout_scale(main),
    );
    let dc = GetDC(h);
    if dc.is_null() {
        return None;
    }
    let read = |x, y| {
        if PtVisible(dc, x, y) != 0 {
            GetPixel(dc, x, y)
        } else {
            u32::MAX
        }
    };
    let rgb = layout
        .sample(read)
        .map(|rgb| (rgb, WorkTint::sample(layout, read)));
    ReleaseDC(h, dc);
    rgb
}
#[cfg(test)]
mod tests {
    use super::*;
    use Profile::*;
    const MODES: [Profile; 5] = [WeChat, WeCom, Ding, LegacyDing, LegacyWork];
    #[test]
    fn every_sample_avoids_all_cutouts_even_at_fractional_dpi() {
        for profile in MODES {
            for dpi in [64, 96, 110, 120, 144, 168, 192, 240, 288, 384] {
                for width in [550, 664, 800, 944, 1086, 1200, 1750] {
                    let width = width * dpi / 96;
                    let layout = Title::new(profile, width, dpi, dpi, false);
                    let mut count = 0;
                    let got = layout.sample(|x, y| {
                        assert!(x >= 0 && x < width);
                        for [l, t, r, b] in layout.holes() {
                            assert!(
                                !(x >= l && y >= t && x < r && y < b),
                                "{profile:?} {dpi} {width} {x} {y}"
                            );
                        }
                        count += 1;
                        0x7a7575
                    });
                    assert!(count >= 3);
                    assert_eq!(got, Some(0x75757a));
                    let right = layout.holes()[0];
                    for offset in [18, 54, 90] {
                        let cx = width - offset * dpi / 96;
                        let cy = BUTTON_HEIGHT * dpi / 192;
                        assert!(cx >= right[0] && cx < right[2] && cy < right[3]);
                        assert!(!caption::header(cx + 216 * dpi / 96, cy, 216, dpi, layout));
                    }
                }
            }
        }
    }
    #[test]
    fn user_wechat_frame_colors_come_from_the_visible_rail() {
        // 2604 x 1540 screenshot at 200%, 432 px sidebar.
        let layout = Title::new(WeChat, 2172, 192, 192, false);
        let sample = |x, y| {
            let screen = x + 432;
            if y < 64 || screen >= 452 {
                0xffffff
            } else {
                0x7a7575
            }
        };
        assert!([125, 129, 137, 151, 161]
            .into_iter()
            .all(|x| sample(2172 - x * 2, 24) == 0xffffff));
        assert_eq!(layout.sample(sample), Some(0x75757a));
        let work = Title::new(WeCom, 2172, 192, 192, false);
        assert_eq!(
            work.sample(|x, _| if x < 800 { 0xf7ebdd } else { 0xfaf7f5 }),
            Some(0xf5f7fa)
        );
        assert_eq!(work.sample(|_, _| u32::MAX), None);
        assert_eq!(work.sample(|_, _| 0), None);
        assert_eq!(work.sample(|_, _| 0x0000f0), None);
    }
    #[test]
    fn known_native_profiles_have_one_row_and_legacy_classes_remain_isolated() {
        assert_eq!(Profile::identify(3, "StandardFrame_DingTalk"), Ding);
        assert_eq!(Profile::identify(4, "WeWorkWindow"), WeCom);
        assert_eq!(Profile::identify(3, "Chrome_WidgetWin_1"), LegacyDing);
        assert_eq!(Profile::identify(4, "WXWorkMainWindow"), LegacyWork);
        for d in [64, 96, 110, 120, 144, 168, 192, 216, 240, 288, 480] {
            let px = |v: i32| v * d / 96;
            for profile in MODES {
                let layout = Title::new(profile, px(1065), d, d, false);
                let [buttons, top, drag] = layout.holes();
                assert_eq!(top[..3], [0, 0, px(1065)]);
                if profile.fused() {
                    assert_eq!(profile.frame_top(d), 0);
                    assert!(top[3] <= px(4));
                    assert!(drag[2] - drag[0] >= px(42));
                    assert_eq!(buttons[3], px(profile.button_height()));
                    assert!(layout.draggable((drag[0] + drag[2]) / 2, px(16)));
                } else {
                    assert_eq!(
                        profile.frame_top(d) + top[3],
                        px(if profile == WeChat { 32 } else { 28 })
                    );
                }
            }
        }
    }
    #[test]
    fn native_buttons_stay_exposed_at_all_widths_scales_and_during_resize() {
        for screen in [96, 120, 144, 168, 192, 216, 240, 288, 480] {
            for d in [screen, (screen * 4 / 5).max(64)] {
                for width in [
                    550, 664, 768, 880, 920, 944, 1065, 1086, 1193, 1280, 1690, 2560,
                ] {
                    let n = |dip| dip * screen / 96;
                    for profile in [WeCom, Ding] {
                        for zoomed in [false, true] {
                            let w = n(width) + 1;
                            let layout = Title::new(profile, w, d, screen, zoomed);
                            let [buttons, grip, drag] = layout.holes();
                            assert_eq!(grip[3] == 0, zoomed);
                            assert!(buttons[0] <= w - BUTTONS * d / 96);
                            let native = |x, y| {
                                let (x, y) = (n(x), n(y));
                                assert!(!layout.draggable(x, y), "{layout:?} at {x},{y}");
                                assert!(
                                    !layout
                                        .holes()
                                        .iter()
                                        .any(|&[l, t, r, b]| x >= l && x < r && y >= t && y < b),
                                    "{layout:?} at {x},{y}"
                                );
                            };
                            match profile {
                                WeCom => {
                                    for x in [12, 26, 100, 183, 215, 320, 376, 395] {
                                        native(x, 16);
                                    }
                                    native(width - 30, 34);
                                }
                                Ding => {
                                    for x in [
                                        16,
                                        32,
                                        56,
                                        190,
                                        width / 2 - 134,
                                        width / 2,
                                        width - 144,
                                        width - 130,
                                    ] {
                                        native(x, 20);
                                    }
                                    if width < 910 {
                                        assert_eq!(drag, [0; 4]);
                                    }
                                }
                                _ => unreachable!(),
                            }
                            for x in [
                                buttons[0],
                                w - 18 * d / 96,
                                w - 54 * d / 96,
                                w - 90 * d / 96,
                            ] {
                                assert!(!layout.draggable(x, n(14)));
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn work_header_tracks_native_columns_without_sampling_the_search_box() {
        for scale in [96, 120, 144, 168, 192, 240] {
            let title = Title::new(WeCom, 1100 * scale / 96, scale, scale, false);
            for (nav, end) in [(160, 400), (64, 304), (160, 365), (64, 419)] {
                let mut calls = 0;
                let palette = WorkTint::sample(title, |x, y| {
                    calls += 1;
                    assert!(title.exposed(x, y));
                    assert_eq!(y, title.native(5));
                    if x < title.native(nav) {
                        0xf7ebdd
                    } else if x < title.native(end) {
                        0xf6f2ef
                    } else {
                        0xfaf7f5
                    }
                })
                .unwrap();
                assert!(calls <= 14);
                assert_eq!((palette.nav, palette.list), (0xddebf7, 0xeff2f6));
                assert_eq!((palette.nav_dip, palette.list_dip), (nav, end));
                let projected = palette.project(title).unwrap();
                assert_eq!(projected.nav_end, title.native(nav));
                assert_eq!(projected.list_end, title.native(end));
            }
        }
    }
    #[test]
    fn work_header_survives_occlusion_but_never_leaks_into_another_scale_or_theme() {
        let title = Title::new(WeCom, 2100, 192, 192, false);
        let palette = WorkTint::sample(title, |x, _| {
            if x < 320 {
                0xf7ebdd
            } else if x < 800 {
                0xf6f2ef
            } else {
                0xfaf7f5
            }
        })
        .unwrap();
        let now = Instant::now();
        let mut cache = Cache::new(WeCom);
        assert!(cache.observe_frame(Some((0xf5f7fa, Some(palette))), now));
        assert!(!cache.observe_frame(Some((0xf5f7fa, None)), now));
        let zoomed = Title {
            zoomed: true,
            ..title
        };
        assert!(cache.work_tint.unwrap().project(zoomed).is_none());
        assert!(WorkTint::sample(zoomed, |_, _| unreachable!()).is_none());
        let small = Title::new(WeCom, 1100, 96, 120, false);
        let top = cache.work_tint.unwrap().project(small).unwrap();
        assert_eq!(
            (top.nav_end, top.list_end, top.grip, top.radius),
            (200, 500, 3, 14)
        );
        assert!(!cache.observe_frame(Some((0x202225, None)), now));
        assert!(cache.work_tint.is_some());
        assert!(cache.observe_frame(Some((0x202225, None)), now));
        assert!(cache.work_tint.is_none());
    }
    #[test]
    fn sliding_work_header_clears_last_list_column_and_preserves_window_controls() {
        let tint = WorkTint {
            nav: 0xddebf7,
            list: 0xeff2f6,
            nav_dip: 160,
            list_dip: 400,
        };
        unsafe {
            // Draw two frames into one memory bitmap, as on the live sidebar.
            let band = motion::Band::scratch(null_mut(), 1280, 12).unwrap();
            let dc = band.dc;
            SetPixel(dc, 1200, 1, 0x345678);
            for left in [216, 88] {
                let title = Title::new(WeCom, 1280 - left, 96, 96, false);
                tint.project(title)
                    .unwrap()
                    .paint(dc, left, 1280 - left, Some(0xf5f7fa));
                assert_eq!(GetPixel(dc, left + 36, 1), 0xf7ebdd);
                assert_eq!(GetPixel(dc, left + 210, 1), 0xf6f2ef);
                assert_eq!(GetPixel(dc, left + 401, 1), 0xfaf7f5);
                assert_eq!(GetPixel(dc, 1200, 1), 0x345678);
            }
            assert_eq!(GetPixel(dc, 615, 1), 0xfaf7f5);
        }
    }
    #[test]
    fn search_field_fill_does_not_become_the_dingtalk_title() {
        let title = Title::new(Ding, 2130, 192, 192, false);
        assert_eq!(
            title.sample(|_, y| if y < 12 { 0x42332c } else { 0x60534d }),
            Some(0x2c3342)
        );
    }
    #[test]
    fn cached_title_never_bleeds_across_accounts_or_one_bad_frame() {
        let mut a = Cache::default();
        let mut b = Cache::default();
        let t = Instant::now();
        assert!(a.observe(Some(0x75757a), t));
        assert!(b.observe(Some(0xf5f7fa), t));
        a.retry();
        assert!(!a.observe(None, t));
        assert!(!a.observe(Some(0xffffff), t));
        assert!(!a.observe(Some(0x75757a), t));
        assert_eq!(a.color(), Some(0x75757a));
        assert!(!a.observe(Some(0x242527), t));
        assert!(a.observe(Some(0x242527), t));
        assert_eq!(a.color(), Some(0x242527));
        assert_eq!(b.color(), Some(0xf5f7fa));
    }
}
