//! Build-time calibration for Win11 x64. Only isolated digits and the plus
//! sign enter this atlas. Real client windows are never involved.
use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};
#[path = "glyph.rs"]
mod glyph;
use glyph::{normalize, Glyph};
#[path = "../typography.rs"]
mod typography;

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

unsafe fn system_templates(bank: &mut Vec<Glyph>) {
    let dc = CreateCompatibleDC(null_mut());
    if dc.is_null() {
        return;
    }
    let mut b: BITMAPINFO = zeroed();
    b.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as _;
    b.bmiHeader.biWidth = 32;
    b.bmiHeader.biHeight = -32;
    b.bmiHeader.biPlanes = 1;
    b.bmiHeader.biBitCount = 32;
    let mut bits = null_mut();
    let bmp = CreateDIBSection(dc, &b, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bmp.is_null() {
        DeleteDC(dc);
        return;
    }
    let old = SelectObject(dc, bmp);
    SetTextColor(dc, 0xffffff);
    SetBkColor(dc, 0);
    for family in ["Segoe UI", "Arial", "Microsoft YaHei UI"] {
        for height in 9..=24 {
            for weight in [400, 600, 700] {
                let font = CreateFontW(
                    -height,
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as _,
                    0,
                    0,
                    ANTIALIASED_QUALITY as _,
                    0,
                    w(family).as_ptr(),
                );
                if font.is_null() {
                    continue;
                }
                let prev = SelectObject(dc, font);
                for n in 0u32..=10 {
                    let ch = if n == 10 { 43 } else { 48 + n as u16 };
                    PatBlt(dc, 0, 0, 32, 32, BLACKNESS);
                    TextOutW(dc, 2, 2, &ch, 1);
                    GdiFlush();
                    let data = std::slice::from_raw_parts(bits as *const u32, 1024);
                    for threshold in [90u32, 105, 120, 144, 168] {
                        if let Some(g) =
                            normalize(n, 24, 26, |x, y| data[y * 32 + x] & 255 > threshold)
                        {
                            if !bank.iter().any(|t| {
                                t.value == n
                                    && t.mask == g.mask
                                    && t.height == g.height
                                    && (t.ratio - g.ratio).abs() < 0.03
                            }) {
                                bank.push(g)
                            }
                        }
                    }
                }
                SelectObject(dc, prev);
                DeleteObject(font);
            }
        }
    }
    // DirectWrite positions glyphs at fractional pixel offsets. Calibrate
    // isolated digit shapes at whole and half pixel centers on this system.
    let text = typography::TextCache::default();
    for size in [10, 11, 12] {
        for dpi in [96, 120, 144, 168, 192] {
            for bold in [false, true] {
                for right in [31, 32] {
                    let style = typography::Style {
                        size,
                        dpi,
                        bold,
                        center: true,
                    };
                    let r = RECT {
                        top: 0,
                        left: 0,
                        right,
                        bottom: 32,
                    };
                    for n in 0..=10 {
                        let ch = if n == 10 {
                            "+".to_owned()
                        } else {
                            n.to_string()
                        };
                        PatBlt(dc, 0, 0, 32, 32, BLACKNESS);
                        if !text.draw(dc, r, &ch, style, 0xffffff) {
                            continue;
                        }
                        GdiFlush();
                        let data = std::slice::from_raw_parts(bits as *const u32, 1024);
                        for threshold in [112, 140, 166] {
                            if let Some(g) =
                                normalize(n, 32, 32, |x, y| data[y * 32 + x] & 255 > threshold)
                            {
                                if !bank.iter().any(|t| {
                                    t.value == n
                                        && t.mask == g.mask
                                        && (t.ratio - g.ratio).abs() < 0.03
                                }) {
                                    bank.push(g);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    text.release();
    SelectObject(dc, old);
    DeleteObject(bmp);
    DeleteDC(dc);
}

// A sample takes 15 bytes, independent of the representation of usize or
// f32. Ink spans at most 32 pixels. Preserve the exact mask and aspect ratio.
pub fn atlas() -> Vec<u8> {
    let mut bank = Vec::new();
    unsafe { system_templates(&mut bank) }
    let mut packed = Vec::with_capacity(bank.len() * 15);
    for n in 0..=10 {
        assert!(
            bank.iter().any(|g| g.value == n),
            "Missing digit {n} in GDI/DirectWrite calibration"
        );
    }
    for g in bank {
        let width = (g.ratio * g.height as f32).round() as u8;
        assert_eq!(width as f32 / g.height as f32, g.ratio);
        assert_eq!(g.mask >> 96, 0);
        packed.extend([g.value as u8, width, g.height as u8]);
        packed.extend_from_slice(&g.mask.to_le_bytes()[..12]);
    }
    packed
}
