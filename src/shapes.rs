//! GDI+ paths in physical coordinates. The rest of the window still uses a
//! memory DC, so native icons and Edit controls share the same DPI transform.
use super::*;
use windows_sys::Win32::Graphics::GdiPlus as gp;
struct Graphics(*mut gp::GpGraphics);
impl Graphics {
    unsafe fn new(dc: HDC) -> Option<Self> {
        let mut g = null_mut();
        if gp::GdipCreateFromHDC(dc, &mut g) != 0 {
            return None;
        }
        gp::GdipSetSmoothingMode(g, gp::SmoothingModeAntiAlias);
        gp::GdipSetPixelOffsetMode(g, gp::PixelOffsetModeHalf);
        Some(Self(g))
    }
}
impl Drop for Graphics {
    fn drop(&mut self) {
        unsafe {
            gp::GdipDeleteGraphics(self.0);
        }
    }
}
pub unsafe fn rounded(dc: HDC, r: RECT, radius: i32, rgb: u32, alpha: u8) -> bool {
    let diameter = (radius * 2).min(r.right - r.left).min(r.bottom - r.top);
    if diameter <= 1 {
        return false;
    }
    let Some(g) = Graphics::new(dc) else {
        return false;
    };
    let mut brush = null_mut();
    if gp::GdipCreateSolidFill((rgb & 0xffffff) | (u32::from(alpha) << 24), &mut brush) != 0 {
        return false;
    }
    let mut path = null_mut();
    let ok = if gp::GdipCreatePath(gp::FillModeWinding, &mut path) == 0 {
        let x = r.right - diameter;
        let y = r.bottom - diameter;
        for (left, top, start) in [
            (r.left, r.top, 180.),
            (x, r.top, 270.),
            (x, y, 0.),
            (r.left, y, 90.),
        ] {
            gp::GdipAddPathArcI(path, left, top, diameter, diameter, start, 90.);
        }
        gp::GdipClosePathFigure(path);
        let status = gp::GdipFillPath(g.0, brush as _, path);
        gp::GdipDeletePath(path);
        status == 0
    } else {
        false
    };
    gp::GdipDeleteBrush(brush as _);
    ok
}
pub unsafe fn stroke(
    dc: HDC,
    origin: (i32, i32),
    d: i32,
    c: u32,
    thickness: f32,
    paths: &[&[(i32, i32)]],
) {
    let Some(g) = Graphics::new(dc) else { return };
    let mut pen = null_mut();
    let scale = d as f32 / 96.;
    if gp::GdipCreatePen1(0xff000000 | c, thickness * scale, gp::UnitPixel, &mut pen) != 0 {
        return;
    }
    gp::GdipSetPenLineJoin(pen, gp::LineJoinRound);
    gp::GdipSetPenLineCap197819(pen, gp::LineCapRound, gp::LineCapRound, gp::DashCapRound);
    for path in paths {
        let pts: Vec<_> = path
            .iter()
            .map(|(x, y)| gp::PointF {
                X: (origin.0 + x) as f32 * scale,
                Y: (origin.1 + y) as f32 * scale,
            })
            .collect();
        gp::GdipDrawLines(g.0, pen, pts.as_ptr(), pts.len() as i32);
    }
    gp::GdipDeletePen(pen);
}
// Using an emoji for the preferences action picks a colored bitmap on
// systems with Segoe UI Emoji, regardless of the foreground color.
pub unsafe fn gear(dc: HDC, center: (i32, i32), dpi: i32, color: u32) {
    let Some(g) = Graphics::new(dc) else { return };
    let scale = dpi as f32 / 96.;
    let (x, y) = (center.0 as f32 * scale, center.1 as f32 * scale);
    let mut pen = null_mut();
    if gp::GdipCreatePen1(0xff000000 | color, 1.4 * scale, gp::UnitPixel, &mut pen) != 0 {
        return;
    }
    gp::GdipSetPenLineJoin(pen, gp::LineJoinRound);
    let mut edge = [gp::PointF { X: 0., Y: 0. }; 48];
    for (i, point) in edge.iter_mut().enumerate() {
        let phase = [-0.38, -0.24, -0.16, 0.16, 0.24, 0.38][i % 6];
        let angle = ((i / 6) as f32 + phase) * std::f32::consts::FRAC_PI_4;
        let radius = [6.8, 7., 9., 9., 7., 6.8][i % 6] * scale;
        point.X = x + angle.cos() * radius;
        point.Y = y + angle.sin() * radius;
    }
    gp::GdipDrawPolygon(g.0, pen, edge.as_ptr(), edge.len() as i32);
    gp::GdipDrawEllipse(
        g.0,
        pen,
        x - 3. * scale,
        y - 3. * scale,
        6. * scale,
        6. * scale,
    );
    gp::GdipDeletePen(pen);
}
pub unsafe fn ring(dc: HDC, r: RECT, d: i32, c: u32) {
    let Some(g) = Graphics::new(dc) else { return };
    let mut pen = null_mut();
    if gp::GdipCreatePen1(
        0xff000000 | c,
        d as f32 * 1.35 / 96.,
        gp::UnitPixel,
        &mut pen,
    ) != 0
    {
        return;
    }
    let dash = [2.0f32, 2.3];
    gp::GdipSetPenDashArray(pen, dash.as_ptr(), 2);
    gp::GdipDrawEllipseI(g.0, pen, r.left, r.top, r.right - r.left, r.bottom - r.top);
    gp::GdipDeletePen(pen);
}
