//! Bound optional image work. Only aggregate Windows memory counters are
//! queried. No client address space or image data is read here.
use super::*;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetPerformanceInfo, K32GetProcessMemoryInfo, PERFORMANCE_INFORMATION,
    PROCESS_MEMORY_COUNTERS_EX2,
};

const MIB: u64 = 1024 * 1024;

pub(crate) fn headroom() -> Option<u64> {
    unsafe {
        let mut p: PERFORMANCE_INFORMATION = zeroed();
        p.cb = size_of::<PERFORMANCE_INFORMATION>() as _;
        if K32GetPerformanceInfo(&mut p, p.cb) == 0 || p.CommitLimit == 0 || p.PageSize == 0 {
            return None;
        }
        Some(p.CommitLimit.saturating_sub(p.CommitTotal) as u64 * p.PageSize as u64)
    }
}

pub(crate) fn shared_bytes(id: u32) -> Option<u64> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if h.is_null() {
            return None;
        }
        let mut p: PROCESS_MEMORY_COUNTERS_EX2 = zeroed();
        p.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as _;
        let ok = K32GetProcessMemoryInfo(h, std::ptr::addr_of_mut!(p).cast(), p.cb);
        CloseHandle(h);
        // Older Windows releases may report only the original counters.
        (ok != 0 && p.cb as usize == size_of::<PROCESS_MEMORY_COUNTERS_EX2>())
            .then_some(p.SharedCommitUsage)
    }
}

#[derive(Default)]
pub(crate) struct System {
    next: Option<Instant>,
    low: bool,
}

impl System {
    pub fn low(&mut self, now: Instant) -> bool {
        if self.next.is_none_or(|t| now >= t) {
            self.next = Some(now + Duration::from_secs(1));
            if let Some(bytes) = headroom() {
                self.update(bytes);
            }
        }
        self.low
    }
    fn update(&mut self, remaining: u64) {
        // Absolute headroom also works when Windows resizes the page file.
        // Hysteresis avoids restarting workers near the low watermark.
        self.low = remaining < if self.low { 1536 * MIB } else { 768 * MIB };
    }
}

#[derive(Default)]
pub(crate) struct Growth {
    next: Option<Instant>,
    baseline: Option<(Instant, u64)>,
    last: u64,
    rises: u8,
    until: Option<Instant>,
}

impl Growth {
    pub fn suspended(&mut self, id: u32, now: Instant) -> bool {
        if self.until.is_some_and(|until| now < until) {
            return true;
        }
        if self.next.is_none_or(|next| now >= next) {
            self.next = Some(now + Duration::from_secs(5));
            if let Some(bytes) = shared_bytes(id) {
                self.record(now, bytes);
            }
        }
        self.until.is_some_and(|until| now < until)
    }

    fn record(&mut self, now: Instant, bytes: u64) {
        let (start, base) = *self.baseline.get_or_insert((now, bytes));
        let elapsed = now.saturating_duration_since(start);
        // A single layout, video, or DPI change can create a large surface.
        // Require repeated growth over multiple independent readings.
        if bytes <= base || elapsed > Duration::from_secs(65) {
            self.baseline = Some((now, bytes));
            self.rises = 0;
        } else {
            if bytes.saturating_sub(self.last) >= 4 * MIB {
                self.rises = self.rises.saturating_add(1);
            }
            if self.rises >= 3 && bytes - base >= 128 * MIB {
                self.until = Some(now + Duration::from_secs(60));
                self.baseline = None;
                self.rises = 0;
            }
        }
        self.last = bytes;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Replay the incident without allocating memory or touching any window.
    // Exercise the actual thresholds independently, since the low system
    // watermark would otherwise pre-empt the per-client counter.
    #[cfg(feature = "live-check")]
    #[test]
    #[ignore = "requires the incident and archived release CSV files"]
    fn replay_incident() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("checks");
        for (file, historical) in [
            ("memory-gap-timeline.csv", true),
            ("memory-042.csv", false),
            ("memory-043.csv", false),
        ] {
            let csv = std::fs::read_to_string(dir.join(file)).unwrap();
            let t = Instant::now();
            let mut guard = Growth::default();
            let mut system = System::default();
            let mut first_low = None;
            let mut first_pause = None;
            let mut last = 0.0;
            let mut next = 0.0;
            for line in csv.lines().skip(1) {
                let cells: Vec<_> = line.split(',').collect();
                if cells.len() < 11
                    || if historical {
                        cells[6] != "Weixin.exe" || cells[7] != "3716"
                    } else {
                        cells[4] != "Weixin.exe"
                    }
                {
                    continue;
                }
                let seconds = cells[1].parse::<f64>().unwrap();
                let bytes = |i: usize| (cells[i].parse::<f64>().unwrap() * MIB as f64) as u64;
                last = seconds;
                system.update(bytes(if historical { 4 } else { 2 }));
                if system.low {
                    first_low.get_or_insert(seconds);
                }
                if seconds < next || first_pause.is_some() {
                    continue;
                }
                next = seconds + 5.0;
                guard.record(
                    t + Duration::from_secs_f64(seconds),
                    bytes(if historical { 8 } else { 6 }),
                );
                if guard.until.is_some() {
                    first_pause = Some(seconds);
                }
            }
            println!("trace={file} seconds={last} low_commit_at={first_low:?} growth_pause_at={first_pause:?}");
            assert!(last >= 115.0);
            if historical {
                assert_eq!(first_low, Some(0.0));
                assert!(first_pause.is_some_and(|s| s <= 65.0));
            } else {
                assert!(first_low.is_none() && first_pause.is_none());
            }
        }
    }

    #[test]
    fn low_commit_has_a_recovery_margin() {
        let mut b = System::default();
        for (mb, paused) in [
            (900, false),
            (512, true),
            (1100, true),
            (1600, false),
            (900, false),
        ] {
            b.update(mb * MIB);
            assert_eq!(b.low, paused);
        }
        assert!(headroom().is_some());
    }

    #[test]
    fn growth_needs_repeated_increases_then_cools_down() {
        let t = Instant::now();
        let mut g = Growth::default();
        for (i, mb) in [100, 500, 500, 500, 100, 141, 184, 230]
            .into_iter()
            .enumerate()
        {
            let at = t + Duration::from_secs(i as u64 * 5);
            g.record(at, mb * MIB);
            assert_eq!(g.until.is_some(), i == 7);
        }
        assert!(g.suspended(0, t + Duration::from_secs(70)));
        assert!(!g.suspended(0, t + Duration::from_secs(96)));
    }
}
