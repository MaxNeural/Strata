//! Unit-free, normalized ink shape shared by the build and the sampler.
#[derive(Clone, Copy)]
pub(crate) struct Glyph {
    pub(crate) value: u32,
    pub(crate) ratio: f32,
    pub(crate) height: usize,
    pub(crate) mask: u128,
}
pub(crate) fn normalize(
    n: u32,
    w: usize,
    h: usize,
    pixel: impl Fn(usize, usize) -> bool,
) -> Option<Glyph> {
    if w == 0 || h == 0 {
        return None;
    }
    let (mut l, mut t, mut r, mut b) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if pixel(x, y) {
                l = l.min(x);
                r = r.max(x);
                t = t.min(y);
                b = b.max(y)
            }
        }
    }
    if t >= b || r < l {
        return None;
    }
    let (w, h) = (r - l + 1, b - t + 1);
    let mut mask = 0u128;
    for i in 0..12 {
        for j in 0..8 {
            mask =
                (mask << 1) | u128::from(pixel(l + (j * 2 + 1) * w / 16, t + (i * 2 + 1) * h / 24));
        }
    }
    Some(Glyph {
        value: n,
        ratio: w as f32 / h as f32,
        height: h,
        mask,
    })
}
