//! Native-size, premultiplied notification badges. A glyph is drawn only
//! when the displayed count changes. Animation reuses the same HICON.
use super::*;
#[cfg(test)]
mod checks;

const SS: i32 = 8;
const RED: [u32; 3] = [255, 76, 78];

pub(super) unsafe fn size() -> i32 {
    GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem().max(96)).clamp(16, 80)
}

// Measure actual ink, not the font's line box. In particular the narrow
// "1" and the compound "9+" need different optical bounds.
unsafe fn ink(n: u32, side: i32) -> Option<(capture::Surface, i32, i32)> {
    let layer = capture::Surface::new(side, side)?;
    let multiple = n > 9;
    let label = if multiple { w("9+") } else { w(&n.to_string()) };
    let font = CreateFontW(
        -side * if multiple { 63 } else { 83 } / 100,
        0,
        0,
        0,
        FW_SEMIBOLD as _,
        0,
        0,
        0,
        DEFAULT_CHARSET as _,
        0,
        0,
        ANTIALIASED_QUALITY as _,
        0,
        w("Segoe UI").as_ptr(),
    );
    if font.is_null() {
        return None;
    }
    let dc = layer.dc;
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, 0xffffff);
    let mut r = RECT {
        left: 0,
        top: 0,
        right: side,
        bottom: side,
    };
    DrawTextW(
        dc,
        label.as_ptr(),
        -1,
        &mut r,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
    SelectObject(dc, old);
    DeleteObject(font);
    let (mut l, mut t, mut r, mut b) = (side, side, 0, 0);
    for (i, pixel) in layer.pixels().iter().enumerate() {
        if pixel & 255 >= 64 {
            let x = i as i32 % side;
            let y = i as i32 / side;
            l = l.min(x);
            r = r.max(x + 1);
            t = t.min(y);
            b = b.max(y + 1);
        }
    }
    (l < r && t < b).then_some((layer, (l + r - side) / 2, (t + b - side) / 2))
}

unsafe fn pixels(n: u32, size: i32) -> Vec<u32> {
    let side = size * SS;
    let ink = (n > 0).then(|| ink(n, side)).flatten();
    let glyph = ink.as_ref().map(|(layer, x, y)| (layer.pixels(), *x, *y));
    let mut pixels = vec![0u32; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - size as f32 / 2.;
            let dy = y as f32 + 0.5 - size as f32 / 2.;
            let alpha = ((size as f32 / 2. + 0.45 - (dx * dx + dy * dy).sqrt()).clamp(0., 1.)
                * 255.)
                .round() as u32;
            if alpha == 0 {
                continue;
            }
            let mut white = 0;
            if let Some((bits, sx, sy)) = glyph {
                let x0 = x * SS + sx;
                let y0 = y * SS + sy;
                for row in y0.max(0)..(y0 + SS).min(side) {
                    for col in x0.max(0)..(x0 + SS).min(side) {
                        white += bits[(row * side + col) as usize] & 255;
                    }
                }
                white = (white + (SS * SS) as u32 / 2) / (SS * SS) as u32;
            }
            let [r, g, b] =
                RED.map(|c| ((c + ((255 - c) * white + 127) / 255) * alpha + 127) / 255);
            pixels[(y * size + x) as usize] = alpha << 24 | r << 16 | g << 8 | b;
        }
    }
    pixels
}

pub(super) unsafe fn mark(n: u32, size: i32) -> HICON {
    let size = size.clamp(16, 80);
    let pixels = pixels(n, size);
    // CreateIcon uses display order. Its monochrome mask is WORD-aligned.
    let stride = ((size + 15) / 16 * 2) as usize;
    let mut mask = vec![0u8; stride * size as usize];
    for (i, pixel) in pixels.iter().enumerate() {
        if *pixel == 0 {
            let x = i % size as usize;
            mask[i / size as usize * stride + x / 8] |= 128 >> (x % 8);
        }
    }
    CreateIcon(
        GetModuleHandleW(null()),
        size,
        size,
        1,
        32,
        mask.as_ptr(),
        pixels.as_ptr().cast(),
    )
}
