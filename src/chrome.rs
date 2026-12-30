//! Shared geometry for caption cutouts, painted buttons and color probes.
//! Only sample actual title pixels from the selected client's own DC.
use super::*;
use std::time::{Duration, Instant};

pub const BUTTON_HEIGHT: i32 = 28;
pub const WECHAT_TITLE: i32 = 32;
const NATIVE_TOP: i32 = 8;

// The WeCom profile and DingTalk search controls occupy their title row.
// Move the interactive row below our caption rather than covering it.
// WeChat's first 32 DIPs contain only the original window chrome.
pub fn frame_top(kind: usize, dpi: i32) -> i32 {
    match kind {
        0 => 0,
        3 | 4 => BUTTON_HEIGHT * dpi / 96 - NATIVE_TOP * dpi / 96,
        _ => 24 * dpi / 96,
    }
}
#[derive(Clone, Copy)]
pub struct Title {
    width: i32,
    dpi: i32,
    kind: usize,
}
impl Title {
    pub fn new(kind: usize, width: i32, dpi: i32) -> Self {
        Self {
            width,
            dpi: dpi.clamp(64, 480),
            kind,
        }
    }
    fn px(&self, n: i32) -> i32 {
        n * self.dpi / 96
    }
    pub fn holes(&self) -> [[i32; 4]; 2] {
        let w = self.width;
        let reserve = match self.kind {
            0 => 172,
            4 => 126,
            _ => 156,
        };
        let height = if self.kind == 4 { BUTTON_HEIGHT } else { 30 };
        [
            [(w - self.px(reserve)).max(0), 0, w, self.px(height)],
            [
                0,
                0,
                w,
                self.px(if self.kind == 0 {
                    WECHAT_TITLE
                } else {
                    NATIVE_TOP
                }),
            ],
        ]
    }
    fn exposed(&self, x: i32, y: i32) -> bool {
        let swatch = if self.kind == 0 {
            (self.px(3)..self.px(10)).contains(&x) && (self.px(35)..=self.px(44)).contains(&y)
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
        if self.kind == 0 {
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

#[derive(Default)]
pub struct Cache {
    color: Option<u32>,
    next: Option<Instant>,
    burst: u8,
    candidate: Option<u32>,
}
impl Cache {
    pub fn retry(&mut self) {
        self.next = None;
        self.burst = 4;
        self.candidate = None;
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
}
impl App {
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
        let value = read_color(self.h, item);
        item.chrome.observe(value, now)
    }
}

unsafe fn read_color(main: HWND, item: &Hosted) -> Option<u32> {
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
    let layout = Title::new(item.c.kind, r.right, placement::layout_scale(main));
    let dc = GetDC(h);
    if dc.is_null() {
        return None;
    }
    let rgb = layout.sample(|x, y| {
        if PtVisible(dc, x, y) != 0 {
            GetPixel(dc, x, y)
        } else {
            u32::MAX
        }
    });
    ReleaseDC(h, dc);
    rgb
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_sample_avoids_all_cutouts_even_at_fractional_dpi() {
        for kind in PLATFORMS {
            for dpi in [64, 96, 110, 120, 144, 168, 192, 240, 288, 384] {
                for width in [550, 664, 800, 944, 1086, 1200, 1750] {
                    let width = width * dpi / 96;
                    let layout = Title::new(kind, width, dpi);
                    let mut count = 0;
                    let got = layout.sample(|x, y| {
                        assert!(x >= 0 && x < width);
                        for [l, t, r, b] in layout.holes() {
                            assert!(
                                !(x >= l && y >= t && x < r && y < b),
                                "{kind} {dpi} {width} {x} {y}"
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
                        assert!(!caption::header(cx, cy, width, 216, dpi));
                    }
                }
            }
        }
    }
    #[test]
    fn user_wechat_frame_colors_come_from_the_visible_rail() {
        // 2604 x 1540 screenshot at 200%, 432 px sidebar.
        let layout = Title::new(0, 2172, 192);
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
        let work = Title::new(4, 2172, 192);
        assert_eq!(
            work.sample(|x, _| if x < 800 { 0xf7ebdd } else { 0xfaf7f5 }),
            Some(0xf5f7fa)
        );
        assert_eq!(work.sample(|_, _| u32::MAX), None);
        assert_eq!(work.sample(|_, _| 0), None);
        assert_eq!(work.sample(|_, _| 0x0000f0), None);
    }
    #[test]
    fn header_has_no_gaps_and_native_tools_remain_reachable() {
        for d in [64, 96, 110, 120, 144, 168, 192, 216, 240, 288, 480] {
            let px = |v: i32| v * d / 96;
            for kind in PLATFORMS {
                let layout = Title::new(kind, px(880), d);
                let top = frame_top(kind, d);
                let band = layout.holes()[1];
                assert_eq!(band[0], 0);
                assert_eq!(band[2], px(880));
                assert_eq!(top + band[3], px(if kind == 0 { 32 } else { 28 }));
                if kind != 0 {
                    assert!(band[3] < px(13));
                    assert!(top + px(16) > px(BUTTON_HEIGHT));
                }
            }
        }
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
