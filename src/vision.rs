use super::*;
#[derive(Default)]
pub struct Observation {
    pub count: Option<u32>,
    pub unknown: bool,
    pub avatar: Vec<u32>,
    #[cfg(test)]
    pub(crate) avatar_area: Option<[usize; 3]>,
    pub(crate) ding_anchor: Option<[i32; 4]>,
}
fn delta(a: u32, b: u32) -> i32 {
    [0, 8, 16]
        .iter()
        .map(|&i| (((a >> i) & 255u32) as i32 - ((b >> i) & 255u32) as i32).abs())
        .max()
        .unwrap()
}
// The HWND can report the new DPI while WeChat's backing surface still
// contains the previous frame. Its rail is about 60 DIPs wide. On a move
// from 200% to 100% the enlarged avatar extends across the badge band,
// and in the reverse direction the divider cuts through the button.
// Check only pixels already in the tile. A low-contrast theme without a
// distinct divider is valid unless we find evidence of a size mismatch.
fn mismatched_wechat_rail(p: &[u32], w: usize) -> bool {
    let at = |x: usize, y: usize| p[y * w + x];
    let rows = (82..114).step_by(2);
    let divider = |x| {
        rows.clone()
            .filter(|&y| delta(at(x - 1, y), at(x, y)) > 10)
            .count()
            >= 13
    };
    if (53..w.min(73)).any(divider) {
        return false;
    }
    (26..53).any(divider)
        || rows
            .filter(|&y| [54, 56, 58].iter().all(|&x| delta(at(3, y), at(x, y)) > 22))
            .count()
            >= 12
}
// DingTalk 7.8.5's expanded rail has a taller header. When an avatar
// is not requested, clipping at y=52 must not move the Messages search
// band up into that header. Identify the icon and label independently of
// any red pixels, so a read (no dot) has the very same bounds.
fn ding_messages(
    p: &[u32],
    w: usize,
    h: usize,
    rail: usize,
) -> Option<(usize, usize, usize, usize)> {
    if !(118..=158).contains(&rail) || w < rail || h < 136 {
        return None;
    }
    let at = |x: usize, y: usize| p[y * w + x];
    let ink = |x: usize, y: usize| delta(at(x, y), at(9, y)) >= 48 && !badge::red(at(x, y));
    let span = |y: usize| (13..39).filter(|&x| ink(x, y)).count();
    let mut y = 98;
    let limit = h.min(142);
    while y < limit {
        if span(y) < 2 {
            y += 1;
            continue;
        }
        let top = y;
        while y < limit && span(y) >= 2 {
            y += 1
        }
        let b = y;
        if !(10..=19).contains(&(b - top)) {
            continue;
        }
        let mid = (top + b) / 2;
        let peak = (top..b).map(span).max().unwrap_or_default();
        if !(11..=19).contains(&peak)
            || !(110..=130).contains(&mid)
            || (top..b).filter(|&row| ink(25, row)).count() < 4
            || (mid - 7..mid + 7)
                .filter(|&row| (46..83).filter(|&x| ink(x, row)).count() >= 3)
                .count()
                < 5
        {
            continue;
        }
        // Stay within the same row and inside its vertical divider.
        return Some((23, rail, mid - 16, (mid + 16).min(h)));
    }
    None
}
// WeCom 5 can draw the rail without publishing any UIA navigation nodes.
// Locate the solid speech balloon rather than assuming the first button is
// Messages. The assistant's hollow ring and a neighbouring envelope are not
// chat indicators. Geometry is in DIP, using local contrast for either theme.
fn wecom_messages(p: &[u32], w: usize, h: usize) -> Option<(usize, usize, usize, usize)> {
    if w < 60 || h < 100 {
        return None;
    }
    let at = |x: usize, y: usize| p[y * w + x];
    let ink = |x: usize, y: usize| delta(at(x, y), at(16, y)) >= 42 && !badge::red(at(x, y));
    let edge = h.min(135);
    let mut y = 58;
    let span = |y| (18..39).filter(|&x| ink(x, y)).count();
    while y < edge {
        if span(y) < 3 {
            y += 1;
            continue;
        }
        let top = y;
        while y < edge && span(y) >= 3 {
            y += 1;
        }
        let bottom = y;
        let height = bottom - top;
        if !(11..=19).contains(&height) {
            continue;
        }
        let mid = (top + bottom) / 2;
        let widest = (top..bottom).map(span).max().unwrap_or_default();
        let solid = (top..bottom)
            .filter(|&y| (23..33).all(|x| ink(x, y)))
            .count();
        if !(13..=19).contains(&widest)
            || solid * 2 < height
            || span(top) + 2 > widest
            || !(mid - 2..=mid + 2).all(|y| (25..31).all(|x| ink(x, y)))
        {
            continue;
        }
        let expanded = w >= 110
            && (mid - 8..mid + 8)
                .filter(|&y| (48..76).filter(|&x| ink(x, y)).count() >= 3)
                .count()
                >= 5;
        // Include the right-aligned counter, ending at the rail divider.
        // A compact rail has an overlaid badge instead.
        let right = if expanded { w.min(160) } else { w.min(62) };
        return Some((29, right, mid.saturating_sub(16), (mid + 16).min(h)));
    }
    None
}

// Analyze a bounded, DPI-normalized strip. Do not include the session pane in the badge search.
#[cfg(test)]
pub fn inspect(raw: &[u32], width: usize, height: usize, dpi: usize, kind: usize) -> Observation {
    inspect_region(
        raw,
        width,
        height,
        dpi,
        kind,
        None,
        true,
        Default::default(),
    )
}
#[allow(clippy::too_many_arguments)]
pub fn inspect_region(
    raw: &[u32],
    width: usize,
    height: usize,
    dpi: usize,
    kind: usize,
    region: Option<[i32; 4]>,
    avatar: bool,
    nav: access::Navigation,
) -> Observation {
    let mut result = Observation::default();
    if !(48..=960).contains(&dpi) || width.checked_mul(height) != Some(raw.len()) || raw.is_empty()
    {
        return result;
    }
    let w = width * 96 / dpi;
    let h = height * 96 / dpi;
    if w < 60 || h < 115 || raw.iter().all(|v| *v == raw[0]) {
        return result;
    }
    let mut p = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            p.push(raw[(y * dpi / 96) * width + x * dpi / 96] & 0xffffff)
        }
    }
    if kind == 0 && mismatched_wechat_rail(&p, w) {
        return result;
    }
    let at = |x: usize, y: usize| p[y * w + x];
    let mut best = (0, 0, 0, 0);
    let mut account = (0, 0, 0, 0);
    // Match a compact, textured square bounded by the flat navigation rail.
    if avatar && region.is_none() {
        for top in (4..55).step_by(2) {
            for left in (4..30).step_by(2) {
                for n in [24, 28, 32, 36, 40, 44, 48] {
                    if left + n >= w - 2 {
                        continue;
                    }
                    let base = at(2, top + n / 2);
                    let mut ink = 0;
                    let mut texture = 0;
                    let mut outside = 0;
                    for i in 0..8 {
                        let a = (i * 2 + 1) * n / 16;
                        for q in [
                            at(left - 2, top + a),
                            at(left + n + 1, top + a),
                            at(left + a, top - 2),
                            at(left + a, top + n + 1),
                        ] {
                            outside += i32::from(delta(q, base) > 38)
                        }
                        for j in 0..8 {
                            let b = (j * 2 + 1) * n / 16;
                            let q = at(left + a, top + b);
                            ink += i32::from(delta(q, base) > 32);
                            texture += i32::from(delta(q, at(left + a + 2, top + b)) > 22)
                        }
                    }
                    let score = ink + texture / 2 - outside * 3;
                    if ink >= 38 && texture >= 6 {
                        let candidate = (score, left, top, n);
                        if score > best.0 {
                            best = candidate;
                        }
                        // DingTalk can show two stacked squares: the personal
                        // portrait in the title row and a higher-contrast
                        // organization logo directly above Messages.
                        if kind == 3 && top + n <= 48 && score > account.0 {
                            account = candidate;
                        }
                    }
                }
            }
        }
    }
    if let Some([l, t, r, b]) = region {
        if l >= 0 && t >= 0 && r <= w as i32 && b <= h as i32 && r - l >= 16 && b - t >= 16 {
            best = (100, l as usize, t as usize, (r - l).min(b - t) as usize);
        }
    }
    let (_, left, top, n) = best;
    let (cx, bottom) = if best.0 >= 42 {
        (left + n / 2, top + n)
    } else {
        match kind {
            0 => (31, 64),
            3 => (31, 55),
            _ => (30, 51),
        }
    };
    let min_y = (bottom + 4).min(h - 1);
    let max_y = (bottom
        + match kind {
            0 => 52,
            3 => 98,
            _ => 108,
        })
    .min(h);
    let mut rail = (cx * 2 + 8).min(w);
    for x in (cx + 17)..w.min(158) {
        let edges = (min_y..max_y)
            .filter(|&y| delta(at(x, y), at(x - 1, y)) > 9)
            .count();
        if edges * 4 > (max_y - min_y) * 3 {
            rail = x;
            break;
        }
    }
    let wide = matches!(kind, 3 | 4) && rail > 90;
    // Keep the navigation anchor stable. A compact rail may have just
    // one lower avatar. On expanded rails never replace a known portrait
    // with the organization logo while the account row is still loading.
    let (quality, ax, ay, side) = if account.0 >= 42 {
        account
    } else if kind == 3 && wide && region.is_none() && top >= 46 {
        (0, 0, 0, 0)
    } else {
        best
    };
    if avatar && quality >= 42 {
        #[cfg(test)]
        {
            result.avatar_area = Some([ax, ay, side]);
        }
        result.avatar.reserve_exact(40 * 40);
        for y in 0..40 {
            for x in 0..40 {
                result
                    .avatar
                    .push(at(ax + x * side / 40, ay + y * side / 40))
            }
        }
    }
    // Compact DingTalk may hide its UIA nodes after a monitor change.
    // Preserve only the detected square in DIPs for the next clipped read.
    if kind == 3 && !wide && nav.message.is_none() && region.is_none() && best.0 >= 42 {
        result.ding_anchor = Some([left, top, left + n, top + n].map(|v| v as i32));
    }
    let x0 = if wide {
        cx.saturating_sub(12)
    } else {
        cx.saturating_sub(4)
    };
    let x1 = if wide { rail } else { rail.min(cx + 34) };
    let detected = match (kind, nav.message) {
        (4, None) => wecom_messages(&p, w, h),
        (3, None) if wide => ding_messages(&p, w, h, rail),
        _ => None,
    };
    let (x0, x1, min_y, max_y) = if let Some(band) = detected {
        band
    } else if let Some([l, t, r, b]) = nav.message {
        let width = (r - l).max(1);
        (
            ((l + width.min(46) / 2 - 5).max(0) as usize).min(w),
            ((r + 12).max(0) as usize).min(w),
            ((t - 6).max(0) as usize).min(h),
            ((b - 3).max(0) as usize).min(h),
        )
    } else if matches!(kind, 3 | 4) {
        let mut top = min_y;
        if let Some([_, t, _, b]) = nav.other {
            if t >= 0 && t as usize <= min_y + 27 {
                top = (b.max(0) as usize).min(h)
            }
        }
        (x0, x1, top, (top + if wide { 39 } else { 46 }).min(h))
    } else {
        (x0, x1, min_y, max_y)
    };
    if x1 <= x0 || min_y >= max_y {
        return result;
    }
    // Geometry is in DIP. Decode at the native pixel density so fractional
    // DPI scaling does not collapse thin strokes or the spaces between digits.
    let native = |n: usize| (n * dpi + 48) / 96;
    let (x0, x1) = (native(x0).min(width), native(x1).min(width));
    let (top, end) = (native(min_y).min(height), native(max_y).min(height));
    if x1 <= x0 || end <= top {
        return result;
    }
    let mut roi = Vec::with_capacity((x1 - x0) * (end - top));
    let mut painted = false;
    for y in top..end {
        if nav.other.is_some_and(|[_, t, _, b]| {
            y >= native(t.max(0) as usize) && y < native(b.max(0) as usize)
        }) {
            roi.extend(std::iter::repeat_n(0, x1 - x0));
        } else {
            let row = &raw[y * width + x0..y * width + x1];
            // Left/right chrome and an avatar may be rendered even when the
            // message button is absent. Alpha-only changes don't count.
            painted |= row.iter().any(|&p| delta(p, row[0]) > 12);
            roi.extend_from_slice(row)
        }
    }
    if painted {
        if let Some((count, unknown)) = crate::badge::detail(&roi, x1 - x0, end - top, dpi) {
            result.count = Some(count);
            result.unknown = unknown;
        }
    }
    result
}
#[test]
fn wechat_old_monitor_surface_is_not_an_avatar_or_a_confirmed_zero() {
    for (reported, painted) in [(96, 192), (192, 96), (96, 96), (120, 120), (192, 192)] {
        let (w, h) = (76 * reported / 96, 134 * reported / 96);
        let pixels: Vec<_> = (0..w * h)
            .map(|i| match (i % w * 96 / painted, i / w * 96 / painted) {
                (60.., _) => 0xe2e2e2,
                (12..48, 41..77) => 0xdcd0c0,
                (36..51, 88..103) => 0xff4848,
                (20..40, 94..110) => 0x00bc83,
                _ => 0x747478,
            })
            .collect();
        for avatar in [true, false] {
            let obs = inspect_region(
                &pixels,
                w,
                h,
                reported,
                0,
                Some([12, 41, 48, 77]),
                avatar,
                Default::default(),
            );
            assert_eq!(obs.count, (painted == reported).then_some(1));
            assert_eq!(obs.avatar.len() == 1600, avatar && reported == painted);
        }
    }
}

#[test]
fn isolate_red_avatar() {
    let mut p = vec![0xf0f0f0; 200 * 240];
    for y in 16..56 {
        for x in 10..50 {
            p[y * 200 + x] = if (x + y) % 5 == 0 { 0xee5555 } else { 0xcc2222 }
        }
    }
    for y in 72..85 {
        for x in 110..123 {
            p[y * 200 + x] = 0xff2222
        }
    }
    let a = inspect(&p, 200, 240, 96, 0);
    assert_eq!(a.avatar.len(), 1600);
    assert_ne!(a.count, Some(1));
    for y in 72..85 {
        for x in 38..51 {
            p[y * 200 + x] = 0xff2222
        }
    }
    assert_eq!(inspect(&p, 200, 240, 96, 0).count, Some(1));
}

#[test]
fn nav_layouts_scaling_and_unknown() {
    for (kind, wide, swap) in [
        (2, true, false),
        (3, true, true),
        (3, false, false),
        (4, false, true),
        (4, true, false),
    ] {
        let rail = if wide { 148 } else { 68 };
        let mut p = vec![0xededed; 168 * 216];
        for y in 0..216 {
            for x in rail..168 {
                p[y * 168 + x] = 0xdddddd
            }
        }
        let (chat, other) = if swap { (116, 65) } else { (65, 116) };
        let rect = |y| [2, y, rail as i32 - 4, y + 46];
        let nav = access::Navigation {
            message: Some(rect(chat)),
            other: Some(rect(other)),
        };
        let add = |p: &mut [u32], y: i32| {
            for yy in y + 5..y + 16 {
                for x in rail - 24..rail - 13 {
                    p[yy as usize * 168 + x] = 0xff3636
                }
            }
        };
        add(&mut p, other);
        // An actual button has an icon even when it has no badge.
        for y in chat + 16..chat + 30 {
            for x in 22..38 {
                p[y as usize * 168 + x] = 0x687388;
            }
        }
        let obs = inspect_region(&p, 168, 216, 96, kind, None, false, nav);
        assert_eq!(obs.count, Some(0));
        add(&mut p, chat);
        for d in [96, 120, 144, 192] {
            let width = 168 * d / 96;
            let height = 216 * d / 96;
            let pixels: Vec<_> = (0..width * height)
                .map(|j| p[(j / width * 96 / d) * 168 + j % width * 96 / d])
                .collect();
            let obs = inspect_region(&pixels, width, height, d, kind, None, false, nav);
            assert_eq!(
                obs.count,
                Some(1),
                "kind={kind} wide={wide} swapped={swap} dpi={d}"
            );
            assert!(obs.unknown && obs.avatar.is_empty());
        }
    }
}

#[test]
fn blank_message_button_is_not_a_confirmed_zero() {
    for kind in [0, 3, 4] {
        let mut p = vec![0x202020; 168 * 216];
        for y in 0..216 {
            for x in 68..168 {
                p[y * 168 + x] = 0xbfbfbf;
            }
            if y < 52 {
                for x in 12..44 {
                    p[y * 168 + x] = 0x376861;
                }
            }
            p[y * 168 + 43] |= 0xff000000;
        }
        let read = |data: &[u32]| {
            inspect_region(data, 168, 216, 96, kind, None, false, Default::default()).count
        };
        assert_eq!(read(&p), None);
        for y in 76..92 {
            for x in 21..41 {
                p[y * 168 + x] = 0x53bcaf;
            }
        }
        assert_eq!(read(&p), Some(0));
        for y in 71..82 {
            for x in 37..48 {
                p[y * 168 + x] = 0xff3943;
            }
        }
        assert_eq!(read(&p), Some(1));
    }
}

#[test]
fn wecom_message_balloon_ignores_assistant_and_mail_without_uia() {
    for (bg, fg) in [
        (0xdfeaff, 0x247cfe),
        (0x182137, 0x9cadbe),
        (0xe5eef8, 0x7a8a9e),
    ] {
        for (cy, assistant) in [(80usize, 112usize), (112, 80)] {
            for wide in [true, false] {
                let (w, h) = (168, 216);
                let mut p = vec![bg; w * h];
                for y in 0..h {
                    for x in 0..w {
                        let d = x.abs_diff(28).pow(2);
                        let b = y.abs_diff(cy).pow(2);
                        let a = y.abs_diff(assistant).pow(2);
                        let label = wide && (48..74).contains(&x) && x % 4 < 2 && b < 36;
                        if d * 49 + b * 64 <= 64 * 49 || (20..=64).contains(&(a + d)) || label {
                            p[y * w + x] = fg;
                        }
                    }
                }
                let right = if wide { 132 } else { 45 };
                for yy in [assistant, 144] {
                    for y in yy - 7..yy + 7 {
                        for x in right - 7..right + 7 {
                            p[y * w + x] = 0xff5a4e;
                        }
                    }
                }
                let read =
                    |p: &[u32]| inspect_region(p, w, h, 96, 4, None, false, Default::default());
                assert_eq!(read(&p).count, Some(0));
                for y in cy - 8..cy + 8 {
                    for x in right - 8..right + 8 {
                        p[y * w + x] = 0xff5a4e;
                    }
                }
                let dot = read(&p);
                assert!(dot.count == Some(1) && dot.unknown);
                for y in 0..10 {
                    for x in 0..6 {
                        if badge::GLYPHS[6][y / 2 * 3 + x / 2] == b'1' {
                            p[(cy - 5 + y) * w + right - 3 + x] = 0xffffff;
                        }
                    }
                }
                let n = read(&p);
                assert_eq!((n.count, n.unknown), (Some(6), false));
            }
        }
    }
}

#[test]
fn ding_account_and_organization_are_separate_from_the_message_badge() {
    for background in [0x282e39, 0xf0f2f6] {
        let mut tile = vec![background; 168 * 168];
        for y in 0..168 {
            let row = &mut tile[y * 168..(y + 1) * 168];
            row[140..].fill(0x858585);
            if (50..82).contains(&y) {
                for (x, pixel) in row.iter_mut().enumerate().take(38).skip(6) {
                    *pixel = if (x + y) % 4 < 2 { 0x1262c0 } else { 0x85aadd };
                }
            }
            if (113..127).contains(&y) {
                row[18..32].fill(0x1686d4);
                row[46..65].fill(0x1686d4);
                row[112..126].fill(0xf03435);
            }
        }
        for loaded in [false, true] {
            if loaded {
                for y in 8..32 {
                    for x in 16..40 {
                        tile[y * 168 + x] = if (x + y) % 9 < 5 { 0xff7700 } else { 0xbb6655 };
                    }
                }
            }
            for dpi in [96, 120, 144, 168, 192, 240] {
                let width = 168 * dpi / 96;
                let pixels: Vec<_> = (0..width * width)
                    .map(|i| tile[i / width * 96 / dpi * 168 + (i % width) * 96 / dpi])
                    .collect();
                let obs = inspect(&pixels, width, width, dpi, 3);
                assert_eq!(obs.count, Some(1));
                assert_eq!(obs.avatar_area.is_some(), loaded, "dpi={dpi}");
                if loaded {
                    let [_, y, size] = obs.avatar_area.unwrap();
                    assert!(y + size <= 48);
                    assert!(matches!(obs.avatar[820], 0xff7700 | 0xbb6655));
                }
            }
        }
    }
}

#[test]
fn ding_expanded_rail_keeps_the_same_row_without_an_avatar() {
    for (bg, fg) in [(0xf5f7fa, 0x1674f4), (0x20222a, 0xb5c7ee)] {
        for unread in [false, true] {
            let mut p = vec![bg; 168 * 216];
            for y in 0usize..216 {
                for x in 0usize..168 {
                    let d = y.abs_diff(120);
                    if x >= 140 {
                        p[y * 168 + x] = 0x888888
                    }
                    if d <= 6
                        && ((18..32).contains(&x) && (d < 5 || (21..29).contains(&x))
                            || (46..73).contains(&x) && x % 3 == 0)
                    {
                        p[y * 168 + x] = fg;
                    }
                    // Unrelated rich header above the first button.
                    if (52..81).contains(&y) && (12..43).contains(&x) && (x + y) % 3 != 0 {
                        p[y * 168 + x] = fg;
                    }
                    if (112..126).contains(&x)
                        && (y.abs_diff(79) < 7 || y.abs_diff(157) < 7 || (unread && d < 7))
                    {
                        p[y * 168 + x] = 0xf03435
                    }
                }
            }
            for dpi in [96, 120, 144, 168, 192, 216, 240] {
                let (w, h) = (168 * dpi / 96, 216 * dpi / 96);
                let raw: Vec<_> = (0..w * h)
                    .map(|j| p[j / w * 96 / dpi * 168 + (j % w) * 96 / dpi])
                    .collect();
                for avatar in [false, true] {
                    let r = inspect_region(&raw, w, h, dpi, 3, None, avatar, Default::default());
                    assert_eq!(
                        r.count,
                        Some(u32::from(unread)),
                        "avatar={avatar} dpi={dpi}"
                    );
                    assert_eq!(r.unknown, unread);
                }
            }
        }
    }
}
