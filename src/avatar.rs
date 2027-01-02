//! Local profile pictures. Keep only a small square of premultiplied pixels,
//! never a GDI+ file-backed image or an open handle to the user's file.
use super::*;
use std::{
    cell::RefCell,
    collections::HashMap,
    path::Path,
    time::{Duration, Instant, SystemTime},
};
use windows_sys::Win32::Graphics::GdiPlus as gp;

const SIDE: i32 = 128;
// 32 bits, GDI-compatible, alpha and premultiplied alpha.
const PARGB: i32 = 0x000e200b;
struct Image(*mut gp::GpImage);
impl Drop for Image {
    fn drop(&mut self) {
        unsafe {
            gp::GdipDisposeImage(self.0);
        }
    }
}
struct Graphics(*mut gp::GpGraphics);
impl Drop for Graphics {
    fn drop(&mut self) {
        unsafe {
            gp::GdipDeleteGraphics(self.0);
        }
    }
}
unsafe fn bitmap(data: &mut [u32], side: i32) -> Option<Image> {
    if !(1..=512).contains(&side) || data.len() != (side * side) as usize {
        return None;
    }
    let mut out = null_mut();
    if gp::GdipCreateBitmapFromScan0(
        side,
        side,
        4 * side,
        PARGB,
        data.as_mut_ptr().cast(),
        &mut out,
    ) != 0
    {
        return None;
    }
    Some(Image(out.cast()))
}
unsafe fn decode(path: &str) -> Option<Vec<u32>> {
    let mut source = null_mut();
    if gp::GdipCreateBitmapFromFile(w(path).as_ptr(), &mut source) != 0 {
        return None;
    }
    let original = Image(source.cast());
    let (mut width, mut height) = (0, 0);
    if gp::GdipGetImageWidth(original.0, &mut width) != 0
        || gp::GdipGetImageHeight(original.0, &mut height) != 0
        || width.min(height) == 0
        || width.max(height) > 32768
        || u64::from(width) * u64::from(height) > 100_000_000
    {
        return None;
    }
    let mut pixels = vec![0u32; (SIDE * SIDE) as usize];
    {
        let cropped = bitmap(&mut pixels, SIDE)?;
        let mut dc = null_mut();
        if gp::GdipGetImageGraphicsContext(cropped.0, &mut dc) != 0 {
            return None;
        }
        let g = Graphics(dc);
        gp::GdipSetCompositingMode(g.0, gp::CompositingModeSourceCopy);
        gp::GdipSetInterpolationMode(g.0, gp::InterpolationModeHighQualityBicubic);
        gp::GdipSetPixelOffsetMode(g.0, gp::PixelOffsetModeHalf);
        let side = width.min(height) as i32;
        if gp::GdipDrawImageRectRectI(
            g.0,
            original.0,
            0,
            0,
            SIDE,
            SIDE,
            (width as i32 - side) / 2,
            (height as i32 - side) / 2,
            side,
            side,
            gp::UnitPixel,
            null(),
            0,
            null_mut(),
        ) != 0
            || gp::GdipFlush(g.0, gp::FlushIntentionSync) != 0
        {
            return None;
        }
    }
    Some(pixels)
}
fn round(pixels: &mut [u32], side: i32, card: bool) {
    let half = side as f32 / 2.;
    let radius = if card { half / 3. } else { half };
    let offset = half - radius;
    for (index, pixel) in pixels.iter_mut().enumerate() {
        let x = (((index as i32 % side) as f32 + 0.5 - half).abs() - offset).max(0.);
        let y = (((index as i32 / side) as f32 + 0.5 - half).abs() - offset).max(0.);
        if x == 0. || y == 0. {
            continue;
        }
        let fade = (radius + 0.5 - (x * x + y * y).sqrt()).clamp(0., 1.);
        if fade < 1. {
            *pixel = u32::from_le_bytes(
                pixel
                    .to_le_bytes()
                    .map(|v| (f32::from(v) * fade).round() as u8),
            );
        }
    }
}
unsafe fn draw_layer(dc: HDC, r: RECT, pixels: &mut [u32], side: i32) -> bool {
    let Some(image) = bitmap(pixels, side) else {
        return false;
    };
    let mut g = null_mut();
    if gp::GdipCreateFromHDC(dc, &mut g) != 0 {
        return false;
    }
    let graphics = Graphics(g);
    gp::GdipSetInterpolationMode(graphics.0, gp::InterpolationModeHighQualityBicubic);
    gp::GdipSetPixelOffsetMode(graphics.0, gp::PixelOffsetModeHalf);
    gp::GdipDrawImageRectI(
        graphics.0,
        image.0,
        r.left,
        r.top,
        r.right - r.left,
        r.bottom - r.top,
    ) == 0
}
pub unsafe fn account(dc: HDC, pixels: &[u32], r: RECT) -> bool {
    portrait(dc, pixels, r, false)
}
pub unsafe fn portrait(dc: HDC, pixels: &[u32], r: RECT, card: bool) -> bool {
    if pixels.len() != 1600 {
        return false;
    }
    let mut copy = pixels.iter().map(|c| c | 0xff000000).collect::<Vec<_>>();
    round(&mut copy, 40, card);
    draw_layer(dc, r, &mut copy, 40)
}
struct Entry {
    checked: Instant,
    stamp: Option<(u64, SystemTime)>,
    pixels: Option<Vec<u32>>,
    circle: Option<Vec<u32>>,
}
impl Entry {
    fn image(&mut self, card: bool) -> Option<&mut [u32]> {
        let tile = self.pixels.as_mut()?;
        if card {
            return Some(tile);
        }
        Some(self.circle.get_or_insert_with(|| {
            let mut circle = tile.clone();
            round(&mut circle, SIDE, false);
            circle
        }))
    }
}
#[derive(Default)]
pub struct LocalImages(RefCell<HashMap<String, Entry>>);
impl LocalImages {
    pub unsafe fn draw(&self, dc: HDC, path: &str, rect: RECT) -> bool {
        self.visit(path, false, false, |p| draw_layer(dc, rect, p, SIDE))
    }
    pub unsafe fn draw_card(&self, dc: HDC, path: &str, rect: RECT) -> bool {
        self.visit(path, false, true, |p| draw_layer(dc, rect, p, SIDE))
    }
    pub unsafe fn validate(&self, path: &str) -> bool {
        self.visit(path, true, true, |_| true)
    }
    unsafe fn visit(
        &self,
        path: &str,
        fresh: bool,
        card: bool,
        render: impl FnOnce(&mut [u32]) -> bool,
    ) -> bool {
        if !Path::new(path).is_absolute() || path.contains('\0') {
            return false;
        }
        let Ok(mut cache) = self.0.try_borrow_mut() else {
            return false;
        };
        let now = Instant::now();
        if !fresh {
            if let Some(entry) = cache.get_mut(path) {
                if now.duration_since(entry.checked) < Duration::from_secs(2) {
                    return entry.image(card).is_some_and(render);
                }
            }
        }
        let stamp = fs::metadata(path)
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| Some((m.len(), m.modified().ok()?)));
        // Two masks per image share the previous 4 MiB maximum.
        if cache.len() >= 32 && !cache.contains_key(path) {
            if let Some(oldest) = cache
                .iter()
                .min_by_key(|(_, entry)| entry.checked)
                .map(|(k, _)| k.clone())
            {
                cache.remove(&oldest);
            }
        }
        let entry = cache.entry(path.to_string()).or_insert(Entry {
            checked: now,
            stamp: None,
            pixels: None,
            circle: None,
        });
        if fresh || stamp != entry.stamp {
            entry.circle = None;
            entry.pixels = stamp.and_then(|_| decode(path)).map(|mut tile| {
                round(&mut tile, SIDE, true);
                tile
            });
            entry.stamp = stamp;
        }
        entry.checked = now;
        entry.image(card).is_some_and(render)
    }
}
