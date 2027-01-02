//! Animate only Strata's own rail and the position of the visible frame.
//! A native chat client is resized once per complete transition. Its contents
//! are never copied into the animation buffer.
use super::*;
use std::time::{Duration, Instant};

pub const TIMER: usize = 6;
pub const NARROW: i32 = 88;
pub const WIDE: i32 = 216;
const TRAVEL: i32 = WIDE - NARROW;
const DURATION_MS: u64 = 190;

pub fn endpoint(compact: bool) -> i32 {
    if compact {
        NARROW
    } else {
        WIDE
    }
}

pub fn between(width: i32, a: i32, b: i32) -> i32 {
    let k = (width - NARROW).clamp(0, TRAVEL);
    (a * (TRAVEL - k) + b * k + TRAVEL / 2) / TRAVEL
}
pub fn button(width: i32) -> i32 {
    between(width, 44, WIDE - 42)
}

pub fn tint(width: i32, a: u32, b: u32) -> u32 {
    let mut rgb = 0;
    for shift in [0, 8, 16] {
        let c = |value: u32| ((value >> shift) & 255u32) as i32;
        rgb |= (between(width, c(a), c(b)) as u32) << shift;
    }
    rgb
}

struct Travel {
    from: i32,
    to: i32,
    start: Instant,
    span: Duration,
}
impl Travel {
    fn new(from: i32, to: i32, start: Instant) -> Self {
        let fraction = (from.abs_diff(to) as f32 / TRAVEL as f32).sqrt();
        let span = Duration::from_millis((DURATION_MS as f32 * fraction).round() as u64);
        Self {
            from,
            to,
            start,
            span,
        }
    }
    fn at(&self, now: Instant) -> i32 {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= self.span {
            return self.to;
        }
        // Hermite ease. A small initial velocity responds immediately, with
        // a zero terminal velocity. Late ticks never play catch-up frames.
        let t = elapsed.as_secs_f64() / self.span.as_secs_f64();
        let eased = t * (0.6 + t * (1.8 - 1.4 * t));
        self.from + ((self.to - self.from) as f64 * eased).round() as i32
    }
}
// A burst of toggles shares at most one prepared text/avatar layer. Its
// contents are exclusively Strata artwork, never a client frame or badge.
// Use the existing housekeeping timer, without another wake-up source.
const IDLE: Duration = Duration::from_millis(850);
pub struct PendingRail {
    due: Instant,
    artwork: Option<(u64, motion::Band)>,
}
pub struct Slide {
    #[cfg(all(test, feature = "live-check"))]
    pub reused: bool,
    signature: Option<u64>,
    travel: Travel,
    pub width: i32,
    dpi: i32,
    size: (i32, i32),
    client: Option<(usize, u32, u64)>,
    pub band: motion::Band,
    pub artwork: Option<motion::Band>,
    pub preparing: bool,
    pub band_width: i32,
    pub dark: bool,
}
unsafe fn enabled() -> bool {
    let mut on: BOOL = 0;
    SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut _ as _, 0) != 0 && on != 0
}
impl App {
    fn rail_signature(&self, dpi: i32, height: i32, dark: bool) -> Option<u64> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        if self.items.is_empty() || self.extra.filter {
            return None;
        }
        let mut key = DefaultHasher::new();
        let slots = ui::account_capacity(height * 96 / dpi);
        let start = self.scroll.min(self.items.len().saturating_sub(slots));
        (dpi, height, dark, self.selected, start).hash(&mut key);
        for (i, item) in self.items.iter().enumerate().skip(start).take(slots) {
            let note = &self.cfg["notes"][&self.extra.keys[i]];
            // Local image files can be edited without a corresponding
            // change to the stored path. Let their own cache revalidate.
            let mode = note["mode"].as_u64().unwrap_or(0);
            if mode == 2 {
                return None;
            }
            item.c.identity().hash(&mut key);
            (item.c.kind, self.number(i), mode, note["color"].as_u64()).hash(&mut key);
            note["name"].as_str().hash(&mut key);
            (item.watch.stale.is_some(), item.watch.paused).hash(&mut key);
            if mode == 0 {
                item.avatar.hash(&mut key);
            }
        }
        Some(key.finish())
    }
    pub(super) fn release_hidden_surfaces(&mut self) {
        // Keep account identities, live badge workers and delivery state.
        // Visible surfaces will be repainted by the restore/layout event.
        self.extra.motion.invalidate();
        self.extra.badge_backgrounds.clear();
        self.extra.text_cache.release();
        if let Some(pending) = self.extra.pending_rail.as_mut() {
            pending.artwork = None;
        }
    }
    pub(super) fn settle_rail(&mut self, force: bool) {
        if self.extra.pending_rail.as_ref().is_some_and(|pending| {
            force
                || (self.extra.slide.is_none()
                    && !self.extra.motion.active
                    && Instant::now() >= pending.due)
        }) {
            self.extra.pending_rail = None;
            self.save();
        }
    }
    unsafe fn new_slide(&mut self, from: i32, to: i32) -> Option<Slide> {
        if self.page != 0
            || self.extra.motion.active
            || self.extra.drag.is_some()
            || self.extra.presence.hidden.is_some()
            || IsIconic(self.h) != 0
            || IsWindowVisible(self.h) == 0
            || !enabled()
            || self.extra.memory.low(Instant::now())
        {
            return None;
        }
        let mut r: RECT = zeroed();
        if GetClientRect(self.h, &mut r) == 0 || r.right < 1 || r.bottom < 1 {
            return None;
        }
        let dpi = self.dpi();
        let band_width = (WIDE + 16) * dpi / 96;
        if band_width >= r.right || i64::from(band_width) * i64::from(r.bottom) > 4_194_304 {
            return None;
        }
        let dc = GetDC(self.h);
        if dc.is_null() {
            return None;
        }
        let dark = self.dark();
        let area = i64::from(band_width) * i64::from(r.bottom);
        // Keep no more than 4 MiB temporarily between transitions.
        let signature = (area <= 1_048_576)
            .then(|| self.rail_signature(dpi, r.bottom, dark))
            .flatten();
        let warmed = self.extra.pending_rail.as_mut().and_then(|p| {
            p.artwork.take().and_then(|(key, layer)| {
                (Some(key) == signature && Instant::now() < p.due).then_some(layer)
            })
        });
        let reused = warmed.is_some();
        let band = motion::Band::scratch(dc, band_width, r.bottom);
        let artwork = warmed.or_else(|| {
            if band.is_some() && !self.items.is_empty() && !self.extra.filter && area <= 2_097_152 {
                motion::Band::scratch(dc, band_width, r.bottom)
            } else {
                None
            }
        });
        ReleaseDC(self.h, dc);
        let band = band?;
        let client = self.items.get(self.selected).map(|v| v.c.identity());
        Some(Slide {
            #[cfg(all(test, feature = "live-check"))]
            reused,
            travel: Travel::new(from, to, Instant::now()),
            width: from,
            dpi,
            size: (r.right, r.bottom),
            client,
            band,
            signature,
            preparing: artwork.is_some() && !reused,
            artwork,
            band_width,
            dark,
        })
    }
    pub(super) unsafe fn toggle_sidebar(&mut self) {
        let from = self.side();
        let compact = !self.on("compact");
        let to = endpoint(compact);
        self.extra.focus = None;
        self.hover = None;
        self.cfg["compact"] = json!(compact);
        if let Some(slide) = &mut self.extra.slide {
            // Reuse the current surface and reverse at the last *presented*
            // position. A second click before the first tick cancels cleanly.
            slide.travel = Travel::new(from, to, Instant::now());
            if from == to {
                self.layout(false);
            }
            return;
        }
        if let Some(slide) = self.new_slide(from, to) {
            if SetTimer(self.h, TIMER, 12, None) != 0 {
                let prepare = slide.preparing;
                self.extra.slide = Some(slide);
                if prepare {
                    self.paint_part(false);
                    if let Some(s) = self.extra.slide.as_mut() {
                        s.preparing = false;
                        s.travel.start = Instant::now();
                    }
                }
                return;
            }
        }
        self.save();
        self.layout(false);
    }
    pub(super) unsafe fn stop_sidebar(&mut self) {
        if let Some(slide) = self.extra.slide.take() {
            KillTimer(self.h, TIMER);
            // Do not block the last visible frame on FlushFileBuffers.
            // A regular settings save supersedes this pending write.
            self.extra.pending_rail = Some(PendingRail {
                due: Instant::now() + IDLE,
                artwork: if slide.preparing {
                    None
                } else {
                    slide.signature.zip(slide.artwork)
                },
            });
        }
    }
    pub(super) unsafe fn sidebar_tick(&mut self, now: Instant) {
        let Some(s) = self.extra.slide.as_mut() else {
            return;
        };
        let mut r: RECT = zeroed();
        let width = s.travel.at(now);
        let dpi = s.dpi;
        if self.page != 0
            || self.extra.motion.active
            || self.extra.presence.hidden.is_some()
            || IsIconic(self.h) != 0
            || IsWindowVisible(self.h) == 0
            || GetClientRect(self.h, &mut r) == 0
            || (r.right, r.bottom) != s.size
            || placement::layout_scale(self.h) != dpi
            || self.items.get(self.selected).map(|v| v.c.identity()) != s.client
        {
            self.layout(false);
            return;
        }
        if width == s.travel.to {
            let mut release = false;
            if let Some(v) = self.items.get_mut(self.selected) {
                if v.chrome.profile.fused() && width != s.width {
                    r.left = width * dpi / 96;
                    if width == NARROW {
                        // The frame has already grown to its full width. Only
                        // move and unclip it, with no extra foreign WM_SIZE.
                        v.slide_to(r.left, r.right, dpi);
                    } else {
                        // Shrink once on the same worker used for a live drag.
                        // A visible native toolbar can block a synchronous
                        // SWP_FRAMECHANGED long after the last animated step.
                        v.live_size(r);
                        release = true;
                    }
                }
            }
            self.place_windows(false, release);
            return;
        }
        if width == s.width {
            return;
        }
        s.width = width;
        if let Some(v) = self.items.get_mut(self.selected) {
            if !v.slide_to(width * dpi / 96, r.right, dpi) {
                self.layout(false);
                return;
            }
        }
        SetPropW(
            self.h,
            windows_sys::core::w!("Strata.RailDips"),
            width as usize as _,
        );
        self.paint_part(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timed_positions_are_monotonic_and_reversible() {
        let start = Instant::now();
        for (from, to) in [(NARROW, WIDE), (WIDE, NARROW)] {
            let run = Travel::new(from, to, start);
            assert_eq!(run.at(start), from);
            let mut last = from;
            for i in 1..=DURATION_MS {
                let now = start + Duration::from_millis(i);
                let x = run.at(now);
                assert!((NARROW..=WIDE).contains(&x));
                assert!((x - last) * (to - from) >= 0);
                let rev = Travel::new(x, from, now);
                assert_eq!(rev.at(now), x);
                assert_eq!(rev.at(now + run.span), from);
                last = x;
            }
            assert_eq!(last, to);
            assert_eq!(run.at(start + Duration::from_secs(10)), to);
        }
    }
    #[test]
    fn controls_and_colours_reach_exact_endpoints() {
        for width in NARROW..=WIDE {
            assert!((28..=width - 28).contains(&button(width)));
            assert_eq!(between(width, NARROW, WIDE), width);
        }
        assert_eq!((button(NARROW), button(WIDE)), (44, 174));
        assert_eq!(tint(NARROW, 0x123456, 0xabcdef), 0x123456);
        assert_eq!(tint(WIDE, 0x123456, 0xabcdef), 0xabcdef);
    }
}
