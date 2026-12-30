use super::*;
pub fn red(p: u32) -> bool {
    let (r, g, b) = (
        ((p >> 16) & 255) as i32,
        ((p >> 8) & 255) as i32,
        (p & 255) as i32,
    );
    r >= 191 && g <= 127 && b <= 144 && r - g >= 96 && (g - b).abs() <= 64
}
// Independently drawn 3x5 glyphs resampled to the 8x12 feature grid.
pub const GLYPHS: [&[u8; 15]; 10] = [
    b"111101101101111",
    b"010110010010111",
    b"111001111100111",
    b"111001111001111",
    b"101101111001001",
    b"111100111001111",
    b"111100111101111",
    b"111001010010010",
    b"111101111101111",
    b"111101111001111",
];
#[cfg(test)]
pub fn analyze(p: &[u32], w: usize, h: usize, dpi: usize) -> Option<u32> {
    detail(p, w, h, dpi).map(|d| d.0)
}
pub fn detail(p: &[u32], w: usize, h: usize, dpi: usize) -> Option<(u32, bool)> {
    if w.checked_mul(h) != Some(p.len()) || dpi == 0 || p.is_empty() || p.iter().all(|x| *x == p[0])
    {
        return None;
    }
    let mut mask: Vec<bool> = p.iter().map(|&x| red(x)).collect();
    let mut result = (0, false);
    let mut stack = Vec::new();
    for i in 0..p.len() {
        if !mask[i] {
            continue;
        }
        mask[i] = false;
        stack.push(i);
        let (mut l, mut t, mut r, mut b, mut area) = (w, h, 0, 0, 0);
        while let Some(k) = stack.pop() {
            let (x, y) = (k % w, k / w);
            l = l.min(x);
            r = r.max(x);
            t = t.min(y);
            b = b.max(y);
            area += 1;
            for next in [
                if x > 0 { k - 1 } else { k },
                if x + 1 < w { k + 1 } else { k },
                k.saturating_sub(w),
                k + w,
            ] {
                if next < p.len() && mask[next] {
                    mask[next] = false;
                    stack.push(next)
                }
            }
        }
        let (cw, ch) = (r - l + 1, b - t + 1);
        if ch < 5 * dpi / 96
            || ch > 32 * dpi / 96
            || cw * 4 < ch * 3
            || cw > ch * 3
            || area * 3 < cw * ch
            || !red(p[t * w + (l + r) / 2])
        {
            continue;
        }
        let n = crate::digits::decode(p, w, [l, t, r, b]);
        result = (n.unwrap_or(1), n.is_none());
        break;
    }
    Some(result)
}
// Scope the bitmap and the last successful recognition to one account's
// worker. Cache only a short-lived fingerprint and count, never an avatar.
#[derive(Default)]
pub(crate) struct Sampler {
    tile: capture::Tile,
    previous: Option<(u64, std::time::Instant, u32, bool)>,
}

impl Sampler {
    pub(crate) unsafe fn read(
        &mut self,
        h: HWND,
        kind: usize,
        region: Option<[i32; 4]>,
        avatar: bool,
        nav: access::Navigation,
        enabled: bool,
    ) -> Option<vision::Observation> {
        if !enabled && !avatar {
            return None;
        }
        let dpi = GetDpiForWindow(h).clamp(96, 480) as i32;
        let width = if !enabled {
            86
        } else if kind == 0 {
            76
        } else {
            nav.message
                .map_or(168, |r| r[2].saturating_add(12).clamp(76, 168))
        };
        let height = if !enabled {
            region.map_or(102, |r| r[3].clamp(48, 108))
        } else if kind == 0 {
            134
        } else {
            // Known WeCom/DingTalk navigation ends well above the rest of
            // the rail. Preserve the larger area for custom layouts.
            let limit = if nav.other.is_none() && region.is_none() {
                168
            } else {
                216
            };
            nav.message.map_or(limit, |r| r[3].clamp(116, 216))
        };
        let scale = |n: i32| (n * dpi + 48) / 96;
        let cut = if avatar {
            0
        } else {
            region.map_or(52, |a| a[3].clamp(40, 96))
        };
        let bounds = [0, scale(cut), scale(width), scale(height - cut)];
        let previous = &mut self.previous;
        let result = self
            .tile
            .inspect(h, bounds, bounds[1], scale(116), |raw, w, lines| {
                use std::hash::{DefaultHasher, Hash, Hasher};
                let stamp = if enabled && !avatar {
                    let mut hasher = DefaultHasher::new();
                    (
                        h as usize,
                        kind,
                        region,
                        nav.message,
                        nav.other,
                        dpi,
                        w,
                        lines,
                    )
                        .hash(&mut hasher);
                    raw[(bounds[1] as usize * w)..].hash(&mut hasher);
                    let key = hasher.finish();
                    if let Some((last, at, n, dot)) = *previous {
                        if last == key && at.elapsed() < std::time::Duration::from_secs(2) {
                            return vision::Observation {
                                count: Some(n),
                                unknown: dot,
                                avatar: Vec::new(),
                            };
                        }
                    }
                    Some(key)
                } else {
                    None
                };
                let mut obs =
                    vision::inspect_region(raw, w, lines, dpi as _, kind, region, avatar, nav);
                if !enabled {
                    obs.count = None;
                    obs.unknown = false;
                }
                *previous = stamp
                    .zip(obs.count)
                    .map(|(key, n)| (key, std::time::Instant::now(), n, obs.unknown));
                obs
            });
        if result.is_none() {
            self.previous = None;
        }
        result
    }
}

#[cfg(test)]
pub unsafe fn read(
    h: HWND,
    kind: usize,
    region: Option<[i32; 4]>,
    avatar: bool,
    nav: access::Navigation,
    enabled: bool,
) -> Option<vision::Observation> {
    Sampler::default().read(h, kind, region, avatar, nav, enabled)
}

pub(crate) unsafe fn small_area(
    h: HWND,
    bounds: [i32; 4],
    accept: impl FnOnce(&[u32], usize, usize) -> bool,
) -> bool {
    capture::Tile::default()
        .inspect(h, bounds, 0, 0, accept)
        .unwrap_or(false)
}
pub unsafe fn row_number(h: HWND, rect: [i32; 4]) -> bool {
    let [l, t, _, b] = rect;
    if !(40..=96).contains(&(b - t)) || !(34..=208).contains(&l) || t < 28 {
        return false;
    }
    let dpi = GetDpiForWindow(h).clamp(96, 480) as i32;
    let scale = |n| n * dpi / 96;
    // Deliberately restrict fallback to the upper-right corner of the row
    // avatar. A red dot by itself cannot authorize a conversation change.
    small_area(
        h,
        [scale(l + 33), scale(t + 1), scale(38), scale(30)],
        |p, w, hgt| matches!(detail(p, w, hgt, dpi as _), Some((1..=100, false))),
    )
}
#[test]
fn samples() {
    let mut p = vec![0x333333; 400];
    assert_eq!(analyze(&p, 20, 20, 96), None);
    p[0] = 0;
    assert_eq!(analyze(&p, 20, 20, 96), Some(0));
    for y in 3..16 {
        for x in 3..16 {
            p[y * 20 + x] = 0xff3030
        }
    }
    assert_eq!(analyze(&p, 20, 20, 96), Some(1));
    for y in 0..5 {
        for x in 0..3 {
            if GLYPHS[8][y * 3 + x] == b'1' {
                for i in 0..2 {
                    for j in 0..2 {
                        p[(4 + y * 2 + i) * 20 + 6 + x * 2 + j] = 0xffffff
                    }
                }
            }
        }
    }
    assert_eq!(analyze(&p, 20, 20, 96), Some(8));
}
#[test]
fn multi_digit() {
    for n in [12, 19, 37, 44, 67, 90, 99] {
        let mut p = vec![0xffffff; 40 * 24];
        for y in 3..20 {
            for x in 2..29 {
                p[y * 40 + x] = 0xea2222
            }
        }
        for (slot, d) in [n / 10, n % 10].iter().copied().enumerate() {
            for y in 0..10 {
                for x in 0..6 {
                    if GLYPHS[d][y / 2 * 3 + x / 2] == b'1' {
                        p[(y + 6) * 40 + x + 8 + slot * 9] = 0xffffff
                    }
                }
            }
        }
        assert_eq!(detail(&p, 40, 24, 96), Some((n as u32, false)), "{n}");
    }
    assert_eq!(detail(&[], 2, 4, 96), None);
}

// Cross-check only a verified, currently visible notification-area icon.
struct TrayProbe {
    owner: u32,
    handles: Vec<HWND>,
}
unsafe extern "system" fn collect_tray(h: HWND, data: LPARAM) -> BOOL {
    let probe = &mut *(data as *mut TrayProbe);
    if pid(h) == probe.owner {
        probe.handles.push(h);
    }
    (probe.handles.len() < 24) as i32
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Frame {
    Dot,
    Green,
    Blank,
    Other,
}
fn blink(frames: &[Frame]) -> Option<u32> {
    if frames.contains(&Frame::Dot) {
        return Some(1);
    }
    if frames.len() < 3 || frames.contains(&Frame::Other) {
        return None;
    }
    if frames.iter().all(|x| *x == Frame::Green) {
        return Some(0);
    }
    // One transition also occurs when a client starts or quits.
    let changes = frames.windows(2).filter(|v| v[0] != v[1]).count();
    (changes >= 2).then_some(1)
}
unsafe fn sample(icon: &NOTIFYICONIDENTIFIER) -> Option<Frame> {
    let mut rect: RECT = zeroed();
    if Shell_NotifyIconGetRect(icon, &mut rect) != 0 {
        return None;
    }
    let (dx, dy) = (rect.right - rect.left, rect.bottom - rect.top);
    if !(12..=96).contains(&dx) || !(12..=96).contains(&dy) {
        return None;
    }
    let center = POINT {
        x: rect.left + dx / 2,
        y: rect.top + dy / 2,
    };
    let top = GetAncestor(WindowFromPoint(center), GA_ROOT);
    let mut name = [0u16; 96];
    let len = GetClassNameW(top, name.as_mut_ptr(), 96);
    if !matches!(
        String::from_utf16_lossy(&name[..len as usize]).as_str(),
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
    ) {
        return None;
    }
    let dc = GetDC(null_mut());
    if dc.is_null() {
        return None;
    }
    let mut n = 0;
    let mut green = 0;
    let mut colored = 0;
    for y in 0..12 {
        for x in 0..12 {
            let bgr = GetPixel(dc, rect.left + x * dx / 12, rect.top + y * dy / 12);
            if bgr == u32::MAX {
                continue;
            }
            let rgb = bgr.swap_bytes() >> 8;
            let (r, g, b) = (
                ((rgb >> 16) & 255) as i32,
                ((rgb >> 8) & 255) as i32,
                (rgb & 255) as i32,
            );
            if r.max(g).max(b) - r.min(g).min(b) > 45 {
                colored += 1
            }
            if x >= 6 && y < 5 && red(rgb) {
                n += 1
            }
            if g >= 131 && g - r >= 31 && g - b >= 31 {
                green += 1
            }
        }
    }
    ReleaseDC(null_mut(), dc);

    Some(if (2..=20).contains(&n) {
        Frame::Dot
    } else if green >= 5 {
        Frame::Green
    } else if colored <= 1 {
        Frame::Blank
    } else {
        Frame::Other
    })
}
pub unsafe fn tray_hint(h: HWND, id: u32, frame: HWND, kind: usize, unique: bool) -> Option<u32> {
    let live = || pid(h) == id && GetParent(h) == frame;
    if !live() {
        return None;
    }
    // WeCom uses a registered GUID and DingTalk uses uID 1000. Never guess
    // per-account ownership for a shared GUID or sample a hidden icon.
    if kind != 0 {
        let icon = shell_icons::locate(id, kind, unique)?;
        return (live() && sample(&icon.icon()) == Some(Frame::Dot) && live()).then_some(1);
    }
    let mut probe = TrayProbe {
        owner: id,
        handles: vec![h],
    };
    EnumWindows(Some(collect_tray), &mut probe as *mut _ as _);
    for owner in probe.handles {
        if pid(owner) != id {
            continue;
        }
        for uid in 0..=4 {
            let mut icon: NOTIFYICONIDENTIFIER = zeroed();
            icon.cbSize = size_of::<NOTIFYICONIDENTIFIER>() as _;
            icon.hWnd = owner;
            icon.uID = uid;
            if !live() {
                return None;
            }
            let Some(first) = sample(&icon) else { continue };
            if first == Frame::Dot {
                return Some(1);
            }
            // Only consider the recognizable green WeChat icon for blink
            // detection. Keep just a state enum, never screen pixels or labels.
            if first == Frame::Other {
                return None;
            }
            let mut frames = vec![first];
            for _ in 0..4 {
                std::thread::sleep(std::time::Duration::from_millis(270));
                if !live() || pid(owner) != id {
                    return None;
                }
                frames.push(sample(&icon)?);
            }
            return blink(&frames);
        }
    }
    None
}
#[test]
fn tray_signal() {
    use Frame::*;
    for a in [
        &[Green, Blank, Blank, Green][..],
        &[Blank, Green, Blank],
        &[Dot],
        &[Other, Dot],
    ] {
        assert_eq!(blink(a), Some(1))
    }
    assert_eq!(blink(&[Green; 5]), Some(0));
    for a in [
        &[Other, Blank, Other][..],
        &[Blank, Blank, Green],
        &[Green, Green, Blank],
        &[Blank; 5],
    ] {
        assert_eq!(blink(a), None)
    }
}
