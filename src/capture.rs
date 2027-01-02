//! Copy a small rectangle of an already painted client surface. Never ask the
//! owner to repaint and never fall back to the desktop or a whole-window copy.
use super::*;

// The largest rail is 168 x 216 DIPs at 500%. Reject unexpected geometry
// before allocating a bitmap. The surface belongs to a single worker thread.
const MAX_W: i32 = 168 * 5;
const MAX_H: i32 = 216 * 5;

// A zeroed, top-down DIB. Icon rendering can allocate a separate, blank
// surface too. Never expose a client's cached Tile to the UI.
pub(crate) struct Surface {
    pub(crate) dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut u32,
    width: i32,
    height: i32,
}

impl Surface {
    pub(crate) unsafe fn new(width: i32, height: i32) -> Option<Self> {
        if !(1..=MAX_W).contains(&width) || !(1..=MAX_H).contains(&height) {
            return None;
        }
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return None;
        }
        let mut s = Self {
            dc,
            bitmap: null_mut(),
            previous: null_mut(),
            pixels: null_mut(),
            width,
            height,
        };
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as _;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        s.bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if s.bitmap.is_null() || bits.is_null() {
            return None;
        }
        s.previous = SelectObject(dc, s.bitmap);
        if s.previous.is_null() || s.previous as isize == -1 {
            s.previous = null_mut();
            return None;
        }
        s.pixels = bits.cast();
        std::ptr::write_bytes(s.pixels, 0, (width * height) as usize);
        Some(s)
    }
    pub(crate) unsafe fn pixels(&self) -> &[u32] {
        GdiFlush();
        std::slice::from_raw_parts(self.pixels, (self.width * self.height) as usize)
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_null() {
                SelectObject(self.dc, self.previous);
            }
            DeleteDC(self.dc);
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
        }
    }
}

struct ClientDc(HWND, HDC);
impl Drop for ClientDc {
    fn drop(&mut self) {
        unsafe {
            ReleaseDC(self.0, self.1);
        }
    }
}

// Reuse the allocation, not the previous contents. This also clears a
// partial copy on failure, an invalidated source, or an early return.
struct Frame<'a>(&'a mut [u32]);
impl Drop for Frame<'_> {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

#[derive(Default)]
pub(crate) struct Tile(Option<Surface>);

// Re-check both the source and the top-level container when the client
// changes parents. A null HWND would make GetDC return a desktop DC.
unsafe fn source(h: HWND) -> Option<(u32, HWND, HWND)> {
    if h.is_null() || IsWindowVisible(h) == 0 || IsHungAppWindow(h) != 0 {
        return None;
    }
    let root = GetAncestor(h, GA_ROOT);
    let id = pid(h);
    if id == 0 || root.is_null() || IsIconic(root) != 0 {
        return None;
    }
    let mut affinity = 0;
    if (GetWindowDisplayAffinity(h, &mut affinity) != 0 && affinity != 0)
        || (root != h && GetWindowDisplayAffinity(root, &mut affinity) != 0 && affinity != 0)
    {
        return None;
    }
    Some((id, GetParent(h), root))
}

// Asynchronously dirty only the small navigation row. There is no
// synchronous draw, background erase, desktop DC or whole-window retry.
// A missing / reparented HWND must never become a desktop invalidation.
pub(crate) unsafe fn request_rail(
    h: HWND,
    id: u32,
    frame: HWND,
    kind: usize,
    message: Option<[i32; 4]>,
) -> bool {
    if !supported(kind)
        || id == 0
        || frame.is_null()
        || !source(h).is_some_and(|(p, f, _)| p == id && f == frame)
    {
        return false;
    }
    let dpi = GetDpiForWindow(h).clamp(96, 480) as i32;
    let px = |v: i32| (v * dpi + 48) / 96;
    let mut rc: RECT = zeroed();
    if GetClientRect(h, &mut rc) == 0 {
        return false;
    }
    let (top, right, bottom) = match message {
        _ if kind == 0 => (54, 76, 134),
        Some([_, t, r, b])
            if (46..216).contains(&t) && (t + 1..=216).contains(&b) && b - t <= 92 =>
        {
            (t - 6, r.saturating_add(12).clamp(76, 168), b)
        }
        _ => (54, 168, 152),
    };
    rc.top = px(top);
    rc.right = rc.right.min(px(right));
    rc.bottom = rc.bottom.min(px(bottom));
    rc.right >= px(48) && rc.bottom > rc.top && InvalidateRect(h, &rc, 0) != 0
}

impl Tile {
    // destination_top preserves the source coordinate system for the vision
    // code. The excluded avatar area is padding, never read from the source.
    pub(crate) unsafe fn inspect<T>(
        &mut self,
        h: HWND,
        bounds: [i32; 4],
        destination_top: i32,
        min_height: i32,
        accept: impl FnOnce(&[u32], usize, usize) -> T,
    ) -> Option<T> {
        let before = source(h)?;
        let [x, y, w, n] = bounds;
        let mut rect: RECT = zeroed();
        if x < 0
            || y < 0
            || destination_top < 0
            || GetClientRect(h, &mut rect) == 0
            || x >= rect.right
            || y >= rect.bottom
        {
            return None;
        }
        let width = w.min(rect.right - x);
        let rows = n.min(rect.bottom - y);
        if width < 8 || rows < 8 {
            return None;
        }
        let height = destination_top.checked_add(rows)?.max(min_height);
        if width > MAX_W || height > MAX_H {
            return None;
        }
        if self
            .0
            .as_ref()
            .is_none_or(|s| s.width != width || s.height != height)
        {
            self.0 = None;
            self.0 = Some(Surface::new(width, height)?);
        }
        let s = self.0.as_mut()?;
        let len = (width * height) as usize;
        let dc = GetDC(h);
        if dc.is_null() {
            return None;
        }
        let client = ClientDc(h, dc);
        let mut clip: RECT = zeroed();
        if GetClipBox(dc, &mut clip) <= NULLREGION
            || clip.right <= x
            || clip.bottom <= y
            || clip.left >= x + width
            || clip.top >= y + rows
        {
            return None;
        }
        let copied = BitBlt(
            s.dc,
            0,
            destination_top,
            width,
            rows,
            client.1,
            x,
            y,
            SRCCOPY,
        );
        let flushed = GdiFlush();
        drop(client);
        // Only access the DIB through Rust after this thread's GDI calls
        // have been flushed. Frame is gone before another copy can start.
        let frame = Frame(std::slice::from_raw_parts_mut(s.pixels, len));
        if copied == 0 || flushed == 0 || source(h) != Some(before) {
            return None;
        }
        let pixels = &mut *frame.0;
        let first = (destination_top * width) as usize;
        let end = first + (rows * width) as usize;
        let fill = pixels[first];
        if pixels[first..end]
            .iter()
            .all(|v| (*v ^ fill) & 0xffffff == 0)
        {
            return None;
        }
        pixels[..first].fill(fill);
        pixels[end..].fill(fill);
        Some(accept(pixels, width as usize, height as usize))
    }
}

#[test]
fn refuses_invalid_sizes_and_desktop_and_blanks_each_frame() {
    unsafe {
        for (w, h) in [(0, 48), (64, -1), (MAX_W + 1, 12), (15, MAX_H + 1)] {
            assert!(Surface::new(w, h).is_none());
        }
        assert!(Tile::default()
            .inspect(null_mut(), [0, 0, 64, 64], 0, 0, |_, _, _| ())
            .is_none());
    }
    let mut buffer = [0x00ab_cdef; 36];
    drop(Frame(&mut buffer));
    assert_eq!(buffer, [0; 36]);
}
