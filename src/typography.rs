//! Draw native DirectWrite layouts onto the window's double-buffered GDI DC.
//! A single-threaded factory and its objects never leave their UI thread.
use super::{HDC, RECT};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
};
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::RECT as Bounds,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::HDC as DeviceContext,
        },
    },
};
use windows_sys::Win32::Graphics::Gdi as gdi;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Style {
    pub size: i32,
    pub dpi: i32,
    pub bold: bool,
    pub center: bool,
}
// An ID2D1DCRenderTarget copies pixels to its bound DC, including transparent
// ones. Render onto a reusable 32-bit layer and blend only the glyphs onto the
// existing panels, preserving shadows, gradients and rounded corners.
struct Layer {
    dc: HDC,
    bitmap: gdi::HBITMAP,
    old: gdi::HGDIOBJ,
    width: i32,
    height: i32,
}
impl Layer {
    unsafe fn new(width: i32, height: i32) -> Result<Self> {
        let dc = gdi::CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return Err(windows::core::Error::from_win32());
        }
        let width = (width.clamp(64, 8192) as u32).next_multiple_of(64) as i32;
        let height = (height.clamp(32, 1024) as u32).next_multiple_of(32) as i32;
        let mut format: gdi::BITMAPINFO = std::mem::zeroed();
        format.bmiHeader.biSize = std::mem::size_of::<gdi::BITMAPINFOHEADER>() as u32;
        format.bmiHeader.biWidth = width;
        format.bmiHeader.biHeight = -height;
        format.bmiHeader.biPlanes = 1;
        format.bmiHeader.biBitCount = 32;
        let mut bits = std::ptr::null_mut();
        let bitmap = gdi::CreateDIBSection(
            dc,
            &format,
            gdi::DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        if bitmap.is_null() {
            let error = windows::core::Error::from_win32();
            gdi::DeleteDC(dc);
            return Err(error);
        }
        let old = gdi::SelectObject(dc, bitmap);
        if old.is_null() {
            let error = windows::core::Error::from_win32();
            gdi::DeleteObject(bitmap);
            gdi::DeleteDC(dc);
            return Err(error);
        }
        Ok(Self {
            dc,
            bitmap,
            old,
            width,
            height,
        })
    }
}
impl Drop for Layer {
    fn drop(&mut self) {
        unsafe {
            gdi::SelectObject(self.dc, self.old);
            gdi::DeleteObject(self.bitmap);
            gdi::DeleteDC(self.dc);
        }
    }
}
// Small, reusable premultiplied labels for the sidebar. Bound both the
// number of native handles and the rounded DIB allocation. A different
// width, DPI, tint or font must never borrow a previously clipped glyph.
const LABEL_BUDGET: usize = 1024 * 1024;
const LABEL_LIMIT: usize = 24;
struct Label {
    key: (i32, i32, Style, u32),
    text: String,
    layer: Layer,
}
impl Layer {
    fn bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
    unsafe fn blend(&self, dc: HDC, r: RECT) -> Result<()> {
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        let blend = gdi::BLENDFUNCTION {
            BlendOp: gdi::AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: gdi::AC_SRC_ALPHA as u8,
        };
        if gdi::AlphaBlend(
            dc, r.left, r.top, width, height, self.dc, 0, 0, width, height, blend,
        ) == 0
        {
            return Err(windows::core::Error::from_win32());
        }
        Ok(())
    }
}
struct Renderer {
    brush: ID2D1SolidColorBrush,
    target: ID2D1DCRenderTarget,
    layer: Layer,
    labels: VecDeque<Label>,
    formats: HashMap<Style, IDWriteTextFormat>,
    write: IDWriteFactory,
}
// Drop COM and GDI objects with the owning app, before process teardown.
#[derive(Default)]
pub struct TextCache(RefCell<Option<Renderer>>);

impl Renderer {
    unsafe fn create() -> Result<Self> {
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let write = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        // The canvas has already been scaled to physical pixels. Use 96 dpi
        // here so the layout bounds line up with native hit targets exactly.
        let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.,
            dpiY: 96.,
            ..Default::default()
        })?;
        target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
        Ok(Self {
            write,
            target,
            brush,
            layer: Layer::new(384, 48)?,
            labels: VecDeque::new(),
            formats: HashMap::new(),
        })
    }
    unsafe fn text_format(&mut self, style: Style) -> Result<IDWriteTextFormat> {
        if let Some(cached) = self.formats.get(&style) {
            return Ok(cached.clone());
        }
        let format = self.write.CreateTextFormat(
            w!("Microsoft YaHei UI"),
            None,
            if style.bold {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            },
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            (style.size * style.dpi) as f32 / 96.,
            w!("zh-CN"),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        if style.center {
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        }
        let ellipsis = self.write.CreateEllipsisTrimmingSign(&format)?;
        format.SetTrimming(
            &DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            },
            &ellipsis,
        )?;
        if self.formats.len() >= 96 {
            self.formats.clear()
        }
        self.formats.insert(style, format.clone());
        Ok(format)
    }
    unsafe fn label(&mut self, dc: HDC, r: RECT, text: &str, style: Style, rgb: u32) -> Result<()> {
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        let key = (width, height, style, rgb);
        if let Some(pos) = self
            .labels
            .iter()
            .position(|v| v.key == key && v.text == text)
        {
            let item = self.labels.remove(pos).unwrap();
            item.layer.blend(dc, r)?;
            self.labels.push_back(item);
            return Ok(());
        }
        let format = self.text_format(style)?;
        let mut label = None;
        if width <= 384 && height <= 64 && text.len() <= 96 {
            let bytes =
                (width as usize).next_multiple_of(64) * (height as usize).next_multiple_of(32) * 4;
            let mut used = self.labels.iter().map(|v| v.layer.bytes()).sum::<usize>();
            while self.labels.len() >= LABEL_LIMIT || used + bytes > LABEL_BUDGET {
                let Some(old) = self.labels.pop_front() else {
                    break;
                };
                used -= old.layer.bytes();
                if old.layer.bytes() == bytes
                    && old.layer.width >= width
                    && old.layer.height >= height
                {
                    label = Some(old.layer);
                }
            }
            if label.is_none() {
                label = Layer::new(width, height).ok();
            }
        }
        if label.is_none() && (width > self.layer.width || height > self.layer.height) {
            self.layer = Layer::new(width.max(self.layer.width), height.max(self.layer.height))?;
        }
        let surface = label.as_ref().unwrap_or(&self.layer);
        let rect = Bounds {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        self.target.BindDC(DeviceContext(surface.dc), &rect)?;
        let utf16 = text.encode_utf16().collect::<Vec<_>>();
        let channel = |shift: u32| ((rgb >> shift) & 255) as f32 / 255.;
        self.brush.SetColor(&D2D1_COLOR_F {
            r: channel(16),
            g: channel(8),
            b: channel(0),
            a: 1.,
        });
        let layout = D2D_RECT_F {
            left: 0.,
            top: 0.,
            right: (r.right - r.left) as f32,
            bottom: (r.bottom - r.top) as f32,
        };
        self.target.BeginDraw();
        self.target.Clear(None);
        self.target.DrawText(
            &utf16,
            &format,
            &layout,
            &self.brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        self.target.EndDraw(None, None)?;
        surface.blend(dc, r)?;
        if let Some(layer) = label {
            self.labels.push_back(Label {
                key,
                text: text.into(),
                layer,
            });
        }
        Ok(())
    }
}

impl TextCache {
    pub fn release(&self) {
        if let Ok(mut r) = self.0.try_borrow_mut() {
            *r = None;
        }
    }
    pub unsafe fn draw(&self, dc: HDC, rect: RECT, text: &str, style: Style, rgb: u32) -> bool {
        if !(1..=8192).contains(&(rect.right - rect.left))
            || !(1..=1024).contains(&(rect.bottom - rect.top))
        {
            return false;
        }
        let Ok(mut r) = self.0.try_borrow_mut() else {
            return false;
        };
        if r.is_none() {
            *r = Renderer::create().ok()
        }
        let Some(renderer) = r.as_mut() else {
            return false;
        };
        if renderer.label(dc, rect, text, style, rgb).is_err() {
            // A lost target must be recreated before the next paint.
            *r = None;
            return false;
        }
        true
    }
}

#[test]
fn repeated_labels_match_cold_pixels_and_release_native_objects() {
    use windows_sys::Win32::Graphics::Gdi::*;
    unsafe {
        let cache = TextCache::default();
        let a = Layer::new(360, 64).unwrap();
        let b = Layer::new(360, 64).unwrap();
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 300,
            bottom: 52,
        };
        let style = Style {
            dpi: 192,
            size: 14,
            bold: true,
            center: false,
        };
        let draw = |layer: &Layer, area: RECT, text: &str, rgb: u32| {
            PatBlt(layer.dc, 0, 0, 360, 64, WHITENESS);
            assert!(cache.draw(layer.dc, area, text, style, rgb));
            GdiFlush();
        };
        draw(&a, rect, "微信 1", 0x00756c);
        draw(&b, rect, "微信 1", 0x00756c);
        assert_eq!(cache.0.borrow().as_ref().unwrap().labels.len(), 1);
        for y in (0..52).step_by(2) {
            for x in (0..300).step_by(3) {
                assert_eq!(GetPixel(a.dc, x, y), GetPixel(b.dc, x, y));
            }
        }
        draw(&b, rect, "微信 1", 0x76dfcf);
        rect.right -= 1;
        draw(&b, rect, "微信 1", 0x76dfcf);
        assert_eq!(cache.0.borrow().as_ref().unwrap().labels.len(), 3);
        for i in 0..48 {
            draw(&b, rect, &format!("账号 {i}"), 0x00756c);
        }
        {
            let r = cache.0.borrow();
            let labels = &r.as_ref().unwrap().labels;
            assert!(labels.len() <= LABEL_LIMIT);
            assert!(labels.iter().map(|v| v.layer.bytes()).sum::<usize>() <= LABEL_BUDGET);
        }
        cache.release();
        assert!(cache.0.borrow().is_none());
    }
}

#[test]
fn transparent_clipped_layouts_at_four_scales() {
    use windows_sys::Win32::Graphics::Gdi::*;
    unsafe {
        let cache = TextCache::default();
        let display = GetDC(std::ptr::null_mut());
        let dc = CreateCompatibleDC(display);
        let bitmap = CreateCompatibleBitmap(display, 380, 92);
        let old = SelectObject(dc, bitmap);
        let canvas = RECT {
            left: 0,
            top: 0,
            right: 380,
            bottom: 92,
        };
        for (dpi, background, color) in [
            (96, 0x252525, 0xfefefe),
            (120, 0xf7f7f7, 0x151515),
            (144, 0x252525, 0xfefefe),
            (192, 0xf7f7f7, 0x151515),
        ] {
            let area = RECT {
                left: 16,
                top: 8,
                right: 16 + 144 * dpi / 96,
                bottom: 8 + 32 * dpi / 96,
            };
            let brush = CreateSolidBrush(background);
            FillRect(dc, &canvas, brush);
            DeleteObject(brush);
            let style = Style {
                size: 14,
                dpi,
                bold: dpi == 144,
                center: dpi == 120,
            };
            assert!(cache.draw(
                dc,
                area,
                "很长的账号备注 & 云端测试窗口 123456789",
                style,
                color
            ));
            GdiFlush();
            let mut ink = 0;
            let mut intermediate = 0;
            for y in 0..canvas.bottom {
                for x in 0..canvas.right {
                    let pixel = GetPixel(dc, x, y);
                    if x < area.left || x >= area.right || y < area.top + 2 || y >= area.bottom - 2
                    {
                        assert_eq!(
                            pixel, background,
                            "unexpected pixel at {x},{y} at {dpi} dpi"
                        );
                    } else if pixel != background {
                        ink += 1;
                        if pixel != color {
                            intermediate += 1;
                        }
                    }
                }
            }
            assert!(
                ink > 80 && intermediate > 25,
                "empty or aliased label at {dpi} dpi"
            );
        }
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(std::ptr::null_mut(), display);
    }
}
