//! Physical hit regions, never screenshots. Only the title, icon and toolbar
//! rows are sampled. Refine changes to single pixels at the client's scale.
pub(super) type Area = [i32; 4];

/// Cover the stable empty part of WeWorkWindow from the first frame. Leave
/// room for the small download control in wide and narrow navigation modes.
/// The measured region fills in the remaining blanks once the client is ready.
pub(super) fn initial(width: i32, dpi: i32) -> Vec<Area> {
    let px = |n| n * dpi / 96;
    let right = (width - px(116)).max(0);
    [
        [0, 0, px(48).min(right), px(18)],
        [px(208), 0, right, px(18)],
        [0, px(18), right, px(23)],
    ]
    .into_iter()
    .filter(|&[l, t, r, b]| l < r && t < b)
    .collect()
}

fn spans(
    length: i32,
    mut stride: impl FnMut(i32) -> i32,
    mut test: impl FnMut(i32) -> Option<bool>,
) -> Option<Vec<[i32; 2]>> {
    if length <= 0 {
        return None;
    }
    let mut result = Vec::new();
    let mut at = 0;
    let mut start = 0;
    let mut inside = test(0)?;
    while at < length - 1 {
        let next = (at + stride(at).max(1)).min(length - 1);
        let yes = test(next)?;
        if inside != yes {
            let (mut l, mut r) = (at, next);
            while r - l > 1 {
                let middle = (l + r) / 2;
                if test(middle)? == inside {
                    l = middle;
                } else {
                    r = middle;
                }
            }
            if inside {
                result.push([start, r]);
            }
            start = r;
            inside = yes;
        }
        at = next;
    }
    if inside {
        result.push([start, length]);
    }
    Some(result)
}

pub(super) fn measure(
    width: i32,
    dpi: i32,
    mut hit: impl FnMut(i32, i32) -> Option<bool>,
) -> Option<Vec<Area>> {
    if !(1..=16384).contains(&width) || !(64..=768).contains(&dpi) {
        return None;
    }
    let px = |n: i32| n * dpi / 96;
    let mut cuts = vec![0, width];
    // The first row contains a small optional download icon. Other rows
    // contain the title and variable-width buttons. Don't infer a button's
    // location from the length or contents of the conversation title.
    for y in [9, 24, 36, 56] {
        let stride = |x| {
            if x >= width - px(160) && y >= 24 {
                px(3)
            } else {
                px(12)
            }
        };
        for span in spans(width, stride, |x| hit(x, px(y)))? {
            cuts.extend(span);
        }
    }
    cuts.sort_unstable();
    cuts.dedup();
    if cuts.len() > 64 {
        return None;
    }
    let mut areas = Vec::new();
    for pair in cuts.windows(2) {
        let (l, r) = (pair[0], pair[1]);
        let x = (l + r - 1) / 2;
        for [t, b] in spans(px(60), |_| px(3), |y| hit(x, y))? {
            areas.push([l, t, r, b]);
        }
    }
    Some(areas)
}

/// Recheck the edges on a conversation change. A full survey is only needed
/// if an edge shifted or an optional button appeared or disappeared.
pub(super) fn matches(
    areas: &[Area],
    width: i32,
    dpi: i32,
    mut hit: impl FnMut(i32, i32) -> Option<bool>,
) -> Option<bool> {
    let px = |n| n * dpi / 96;
    let mut points = vec![(px(184), px(9)), (px(92), px(9))];
    for &[l, t, r, b] in areas {
        let x = (l + r - 1) / 2;
        let y = (t + b - 1) / 2;
        points.extend([
            (l, y),
            (l - 1, y),
            (r - 1, y),
            (r, y),
            (x, t),
            (x, t - 1),
            (x, b - 1),
            (x, b),
        ]);
    }
    // The left and right ends of the space beside the title can both change.
    for x in (0..width).step_by(px(48).max(1) as usize) {
        points.push((x, px(36)));
    }
    points.sort_unstable();
    points.dedup();
    for (x, y) in points {
        if x < 0 || x >= width || y < 0 || y >= px(60) {
            continue;
        }
        let old = areas
            .iter()
            .any(|&[l, t, r, b]| x >= l && x < r && y >= t && y < b);
        if hit(x, y)? != old {
            return Some(false);
        }
    }
    Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_layout_skips_controls_without_waiting_for_the_client() {
        for dpi in [96, 120, 144, 168, 192, 240] {
            let px = |n: i32| n * dpi / 96;
            let rects = initial(px(1065), dpi);
            let contains = |x, y| {
                rects
                    .iter()
                    .any(|&[l, t, r, b]| (l..r).contains(&px(x)) && (t..b).contains(&px(y)))
            };
            for (x, y) in [(26, 9), (164, 19), (241, 11), (360, 19)] {
                assert!(contains(x, y));
            }
            for (x, y) in [
                (184, 9),
                (90, 9),
                (240, 30),
                (365, 30),
                (25, 30),
                (1040, 10),
            ] {
                assert!(!contains(x, y));
            }
        }
    }
    #[test]
    fn refresh_detects_a_changed_title_or_download_control() {
        let profile = |x: i32, y: i32, title: i32| y < 24 || (x >= title && y < 50);
        let areas = measure(1080, 96, |x, y| Some(profile(x, y, 470))).unwrap();
        assert_eq!(
            matches(&areas, 1080, 96, |x, y| Some(profile(x, y, 470))),
            Some(true)
        );
        assert_eq!(
            matches(&areas, 1080, 96, |x, y| Some(profile(x, y, 530))),
            Some(false)
        );
        assert_eq!(
            matches(&areas, 1080, 96, |x, y| Some(
                profile(x, y, 470) && !(y < 17 && (176..192).contains(&x))
            )),
            Some(false)
        );
        assert_eq!(matches(&areas, 1080, 96, |_, _| None), None);
    }
    #[test]
    fn title_controls_are_holes_in_the_input_region() {
        for dpi in [96, 120, 144, 168, 192, 240] {
            for width in [720, 1065, 1300] {
                let px = |n: i32| n * dpi / 96;
                let expected = |x, y| {
                    y < px(24) && !(x >= px(176) && x < px(192) && y >= px(4) && y < px(17))
                        || (px(24)..px(52)).contains(&y)
                            && x >= px(417)
                            && !(x < px(469) && (px(26)..px(49)).contains(&y))
                            && x < px(width - 130)
                };
                let areas = measure(px(width), dpi, |x, y| Some(expected(x, y))).unwrap();
                for x in 0..px(width) {
                    for y in 0..px(60) {
                        let included = areas
                            .iter()
                            .any(|&[l, t, r, b]| l <= x && x < r && t <= y && y < b);
                        assert_eq!(expected(x, y), included, "dpi={dpi} at ({x},{y})");
                    }
                }
            }
        }
    }
    #[test]
    fn interrupted_or_unknown_header_never_defaults_to_full_coverage() {
        let mut count = 0;
        assert!(measure(990, 144, |_, _| {
            count += 1;
            (count < 15).then_some(true)
        })
        .is_none());
        assert!(measure(990, 144, |_, _| Some(false)).unwrap().is_empty());
        assert!(measure(0, 96, |_, _| Some(true)).is_none());
    }
}
