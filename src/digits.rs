//! Compact in-memory glyph bank. Normalization uses the ink bounding box,
//! not the badge rectangle. No image from a client enters the bank.
mod glyph;
use glyph::{normalize, Glyph};
use std::sync::OnceLock;

static BANK: OnceLock<Vec<Glyph>> = OnceLock::new();
const ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/strata-digits.bin"));

// GDI/DirectWrite calibration runs in build.rs once instead of delaying the
// first unread signal on every launch. Unpack lazily only for numeric alerts.
fn bank() -> &'static [Glyph] {
    BANK.get_or_init(|| {
        let mut bank = Vec::with_capacity(10 + ATLAS.len() / 15);
        for (i, g) in crate::badge::GLYPHS.iter().enumerate() {
            if let Some(t) = normalize(i as u32, 3, 5, |x, y| g[y * 3 + x] == b'1') {
                bank.push(t)
            }
        }
        for row in ATLAS.as_chunks::<15>().0 {
            let mut bits = [0; 16];
            bits[..12].copy_from_slice(&row[3..]);
            bank.push(Glyph {
                value: row[0] as u32,
                ratio: row[1] as f32 / row[2] as f32,
                height: row[2] as usize,
                mask: u128::from_le_bytes(bits),
            });
        }
        bank
    })
}
fn classify(w: usize, h: usize, pixel: impl Fn(usize, usize) -> bool) -> Option<u32> {
    let input = normalize(0, w, h, &pixel)?;
    if input.ratio < 0.28 {
        return Some(1);
    }
    if input.ratio > 1.2 {
        return None;
    }
    let mut scores = [-1.0f32; 11];
    let a = input.mask.count_ones() as f32;
    for g in bank() {
        let b = g.mask.count_ones() as f32;
        let shared = (g.mask & input.mask).count_ones() as f32;
        let corr =
            (shared - a * b / 96.0) / ((a - a * a / 96.0) * (b - b * b / 96.0)).max(0.0001).sqrt();
        // Similar shapes from quite different font sizes should not displace
        // a close match at the observed cap height.
        let size_error = if g.height == 5 && g.mask == input.mask {
            0.
        } else {
            g.height.abs_diff(input.height) as f32 / g.height.max(input.height) as f32
        };
        let score = corr - 0.22 * (g.ratio - input.ratio).abs() - 0.34 * size_error;
        scores[g.value as usize] = f32::max(scores[g.value as usize], score);
    }
    let mut order = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    order.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
    let n = order[0];
    // Zero has a tall continuous hole, while the counter of 9 ends near
    // the middle. This resolves small-font ties on fractional stems.
    if n == 9
        && order[1] == 0
        && scores[0] > 0.56
        && scores[n] - scores[0] < 0.12
        && (w * 2 / 5..=w * 3 / 5).any(|x| {
            pixel(x, 0)
                && pixel(x, h - 1)
                && (h / 4..h - h / 4).all(|y| !pixel(x, y))
                && (h / 4..h - h / 4)
                    .all(|y| (0..x).any(|a| pixel(a, y)) && (x + 1..w).any(|a| pixel(a, y)))
        })
    {
        return Some(0);
    }
    (scores[n] > 0.46 && (scores[n] > 0.88 || scores[n] - scores[order[1]] >= 0.016))
        .then_some(n as u32)
}
pub fn decode(p: &[u32], stride: usize, rect: [usize; 4]) -> Option<u32> {
    let [l, t, r, b] = rect;
    let (cw, ch) = (r + 1 - l, b + 1 - t);
    if ch < 9 || cw < 6 {
        return None;
    }
    let mut tone = vec![0u8; cw * ch];
    for y in t + 1..b {
        let mut range = (l..=r).filter(|&x| super::badge::red(p[y * stride + x]));
        let Some(left) = range.clone().next() else {
            continue;
        };
        let Some(right) = range.next_back() else {
            continue;
        };
        for x in left + 1..right {
            let v = p[y * stride + x];
            if (v >> 16) & 255 > 174 && !super::badge::red(v) {
                tone[(y - t) * cw + x - l] = (v as u8).min((v >> 8) as u8);
            }
        }
    }
    if !tone.iter().any(|q| *q > 159) {
        return None;
    }
    // At small sizes, a single subpixel can either close a loop or join
    // adjacent digits. Require agreement across different ink thresholds.
    let mut votes = [0u8; 101];
    let mut ink = vec![false; cw * ch];
    let mut count = 0;
    let mut best = 0;
    for cutoff in [158, 137, 179, 149, 192] {
        for (out, level) in ink.iter_mut().zip(&tone) {
            *out = *level > cutoff;
        }
        if let Some(n) = read_ink(&ink, cw, ch) {
            votes[n as usize] += 1;
            count += 1;
            if votes[n as usize] > votes[best] {
                best = n as usize;
            }
            if votes[best] == 3 {
                return Some(best as u32);
            }
        }
    }
    (votes[best] * 2 > count).then_some(best as u32)
}
fn read_ink(ink: &[bool], cw: usize, ch: usize) -> Option<u32> {
    let mut spans = Vec::new();
    let mut start = None;
    for x in 0..cw {
        let active = (1..ch - 1).any(|y| ink[y * cw + x]);
        if active {
            start.get_or_insert(x);
        } else if let Some(left) = start.take() {
            spans.push((left, x))
        }
    }
    if spans.is_empty() || spans.len() > 3 {
        return None;
    }
    let mut digits = 0u32;
    for (a, z) in spans {
        let mut top = ch;
        let mut bottom = 0;
        for y in 0..ch {
            if (a..z).any(|x| ink[y * cw + x]) {
                top = top.min(y);
                bottom = bottom.max(y)
            }
        }
        if top >= bottom {
            return None;
        }
        let height = bottom - top + 1;
        let width = z - a;
        if height * 3 < ch && (digits < 9 || height * 5 < ch) {
            return None;
        }
        let pixel = |x: usize, y: usize| ink[(top + y) * cw + a + x];
        // If two rendered digits share a row, there need not be a completely
        // empty column between them. Only split a wide component through a
        // shallow bridge and require both halves to classify independently.
        if width * 5 > height * 6 && width * 5 < height * 11 && digits == 0 {
            let mut cuts: Vec<_> = (width * 2 / 5..=width * 3 / 5)
                .map(|mid| {
                    (
                        (0..height)
                            .filter(|&y| pixel(mid - 1, y) && pixel(mid, y))
                            .count(),
                        (mid * 2).abs_diff(width),
                        mid,
                    )
                })
                .filter(|(depth, _, _)| depth * 3 <= height)
                .collect();
            cuts.sort_unstable();
            let joined = cuts.into_iter().find_map(|(_, _, mid)| {
                let left = classify(mid, height, pixel)?;
                let right = classify(width - mid, height, |x, y| pixel(x + mid, y))?;
                ((1..=9).contains(&left) && right <= 9).then_some(left * 10 + right)
            })?;
            digits = joined;
            continue;
        }
        let n = classify(width, height, pixel)?;
        if n == 10 {
            return (digits >= 9).then_some(100);
        }
        if n == 0 && digits == 0 {
            return None;
        }
        digits = digits * 10 + n;
    }
    (digits != 0).then_some(digits.min(100))
}
#[test]
fn number_bank() {
    assert!(bank().len() > 60);
    assert_eq!(ATLAS.len() % 15, 0);
    let mut seen = [false; 11];
    for row in ATLAS.as_chunks::<15>().0 {
        assert!((1..=32).contains(&row[1]) && (2..=32).contains(&row[2]));
        assert!(row[3..].iter().any(|&b| b != 0));
        seen[row[0] as usize] = true;
    }
    assert!(seen.into_iter().all(|v| v));
    for d in 0..10 {
        let t = crate::badge::GLYPHS[d];
        assert_eq!(
            classify(6, 10, |x, y| t[y / 2 * 3 + x / 2] == b'1'),
            Some(d as u32)
        );
    }
}
