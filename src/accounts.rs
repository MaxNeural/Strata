use super::*;
use std::{io::Write, os::windows::ffi::OsStrExt, path::Path};
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};

static NEXT: AtomicU64 = AtomicU64::new(1);
type ResultFor<T> = Receiver<(u64, T)>;
#[derive(Default)]
pub struct Watch {
    pub ordinal: usize,
    pub display: usize,
    serial: u64,
    profile: Option<ResultFor<Option<access::PublicProfile>>>,
    worker: Option<Worker>,
    pending: bool,
    sample_dpi: u32,
    discard_frame: bool,
    confirm_zero: bool,
    growth: budget::Growth,
    pub paused: bool,
    unchanged_since: Option<Instant>,
    burst_until: Option<Instant>,
    last_repaint_hint: Option<Instant>,
    rail_due: bool,
    // A platform-specific notification can arrive before its rail paints.
    // A provisional dot never contributes a number or authorizes a click.
    notice_until: Option<Instant>,
    check_icon: bool,
    tray_job: Option<ResultFor<Option<u32>>>,
    last_tray: Option<Instant>,
    last_avatar: Option<Instant>,
    last_good: Option<Instant>,
    first_blank: Option<Instant>,
    // Freshly mounted windows can present the navigation background before
    // painting badges. A positive is actionable at once. Only the initial
    // zero needs a second, separate observation.
    zero_since: Option<Instant>,
    avatar_misses: u8,
    pub(crate) urgent: bool,
    #[cfg(test)]
    pub(crate) period: u64,
    region: Option<[i32; 4]>,
    nav: access::Navigation,
    nav_job: Option<ResultFor<Option<access::Navigation>>>,
    last_nav: Option<Instant>,
    resolved: bool,
    // Only a hash of public profile metadata, valid for the current HWND.
    // Keep it separate from the UI key so a third duplicate is also caught.
    profile_id: Option<String>,
    ambiguous: bool,
    pub edited: bool,
    tries: u8,
    last_profile: Option<Instant>,
    last_image: Option<Instant>,
    pub unknown: bool,
    image_enabled: bool,

    // Keep the last evidence for a muted sidebar indicator. It must never
    // drive tray navigation, taskbar totals or a conversation change.
    pub stale: Option<(u32, bool)>,
    #[cfg(test)]
    pub(crate) samples: Vec<(Option<u32>, bool)>,
}
impl Watch {
    #[cfg(test)]
    pub(crate) fn check_badges_only(&mut self) {
        self.resolved = true;
        self.last_image = None;
    }

    // A request already in flight may still return the previous source frame.
    // Tests that advance a fixture must wait for a request started after it.
    #[cfg(test)]
    pub(crate) fn issued_observations(&self) -> usize {
        self.samples.len() + usize::from(self.pending && self.image_enabled)
    }
    #[cfg(all(test, feature = "live-check"))]
    pub(crate) fn observed_navigation(&self) -> access::Navigation {
        self.nav
    }
    pub fn reset_badge(&mut self) {
        self.stop_worker();
        self.unchanged_since = None;
        self.clear_notices();
        self.unknown = false;
        self.stale = None;
        self.first_blank = None;
        self.zero_since = None;
        self.confirm_zero = false;
        self.tray_job = None;
        self.last_good = None;
        self.image_enabled = false;
        self.nav_job = None;
        self.urgent = true;
        self.last_image = None;
        self.nav = Default::default();
        self.last_nav = None;
    }
    fn client_scale(&mut self, dpi: u32) {
        if dpi == 0 || self.sample_dpi == dpi {
            return;
        }
        if std::mem::replace(&mut self.sample_dpi, dpi) == 0 {
            return;
        }
        // A parked HWND can move to a different monitor independently of
        // the host. Keep its last avatar and unread count while it redraws.
        // Drain the existing mailbox instead of spawning a second worker.
        self.discard_frame = self.pending;
        self.confirm_zero = true;
        self.zero_since = None;
        self.last_image = None;
        self.rail_due = true;
        self.refresh_avatar();
        // The profile rectangle is already in DIPs. The Messages button
        // may, however, change rows when a client switches its rail mode.
        self.nav_job = None;
        self.nav = Default::default();
        self.last_nav = None;
    }
    #[cfg(test)]
    pub(crate) fn age_blank(&mut self) {
        self.first_blank = Some(Instant::now() - Duration::from_secs(6));
    }
    pub fn reliable(&self) -> bool {
        self.last_good.is_some_and(|t| t.elapsed().as_secs() < 3)
            && self.first_blank.is_none()
            && self.stale.is_none()
    }
    pub(crate) fn always_blank(&self) -> bool {
        !self.paused
            && self.last_good.is_none()
            && self.first_blank.is_some_and(|t| t.elapsed().as_secs() >= 3)
    }
    fn clear_notices(&mut self) {
        self.burst_until = None;
        self.notice_until = None;
        self.last_repaint_hint = None;
        self.rail_due = false;
        self.check_icon = false;
    }
    pub(crate) fn provisional(&self) -> bool {
        self.notice_until.is_some() && !self.paused
    }
    fn show_notice(&mut self, now: Instant) -> bool {
        let changed = self.notice_until.is_none();
        self.notice_until = Some(now + Duration::from_secs(8));
        changed
    }
    fn expire_notice(&mut self, now: Instant, parked: bool, confirmed: bool) -> bool {
        if self
            .notice_until
            .is_some_and(|until| confirmed || !parked || now >= until)
        {
            self.notice_until = None;
            true
        } else {
            false
        }
    }
    unsafe fn refresh_rail(&mut self, c: &Candidate, frame: HWND, now: Instant, wait: Duration) {
        // WinEvent hints can arrive in groups. Coalesce them with the slow
        // fallback for clients that stop repainting while parked.
        if self.paused
            || self
                .last_repaint_hint
                .is_some_and(|t| now.saturating_duration_since(t) < wait)
        {
            return;
        }
        self.last_repaint_hint = Some(now);
        self.rail_due = false;
        if capture::request_rail(c.h, c.pid, frame, c.kind, self.nav.message) {
            self.urgent = true;
        }
    }
    fn interval(&self, kind: usize) -> Duration {
        #[cfg(test)]
        if self.period > 0 {
            return Duration::from_millis(self.period);
        }
        if self.urgent {
            return Duration::from_millis(45);
        }
        if self.burst_until.is_some_and(|t| Instant::now() < t) {
            return Duration::from_millis(80);
        }
        if self.zero_since.is_some() {
            return Duration::from_millis(100);
        }
        if self.first_blank.is_some_and(|t| t.elapsed().as_secs() >= 2) {
            return Duration::from_millis(650);
        }
        let idle = self
            .unchanged_since
            .is_some_and(|t| t.elapsed() >= Duration::from_secs(5));
        let ms = match (kind, idle) {
            (0, false) => 100,
            (0, true) => 145,
            (3 | 4, false) => 125,
            (3 | 4, true) => 165,
            _ => 360,
        };
        Duration::from_millis(ms)
    }
    fn observe(&mut self, unread: &mut u32, count: Option<u32>, dot: bool) -> bool {
        let now = Instant::now();
        if (self.last_good.is_none() && matches!(count, None | Some(0)))
            || (self.confirm_zero && count == Some(0))
        {
            let first = self.last_good.is_none() && self.stale.is_none();
            if first {
                self.stale = Some((*unread, self.unknown));
                self.rail_due = true;
            }
            if count.is_none() {
                self.zero_since = None;
                self.first_blank.get_or_insert(now);
                return first && !self.provisional();
            }
            // A cached reading may still belong to a half-painted rail. The
            // worker re-hashes the current pixels on every observation.
            if now.saturating_duration_since(*self.zero_since.get_or_insert(now))
                < Duration::from_millis(100)
            {
                return first && !self.provisional();
            }
        }
        self.zero_since = None;
        if let Some(n) = count {
            self.confirm_zero = false;
            self.first_blank = None;
            self.last_good = Some(Instant::now());
            let stale = self.stale.take().is_some();
            let old = (*unread, self.unknown);
            *unread = n;
            self.unknown = n != 0 && dot;
            let changed = stale || old != (n, self.unknown);
            if changed || self.unchanged_since.is_none() {
                self.unchanged_since = self.last_good;
            }
            return changed;
        }
        self.unchanged_since = None;
        if self.first_blank.get_or_insert_with(Instant::now).elapsed()
            >= Duration::from_millis(5400)
            && self.stale.is_none()
        {
            self.stale = Some((*unread, self.unknown));
            *unread = 0;
            self.unknown = false;
            return true;
        }
        false
    }
}
#[derive(Clone, Copy)]
pub struct Drag {
    pub from: usize,
    pub target: usize,
    pub start: POINT,
    pub moved: bool,
}

pub fn sanitize(cfg: &mut Value) {
    if !cfg.is_object() {
        *cfg = json!({});
        return;
    }
    let keep =
        |k: &str| !k.starts_with('~') && !["1-", "1:", "2-", "2:"].iter().any(|s| k.starts_with(s));
    if let Some(paths) = cfg.get_mut("paths").and_then(Value::as_array_mut) {
        for (i, p) in paths.iter_mut().enumerate() {
            if !supported(i) {
                *p = json!("");
            }
        }
        paths.truncate(APPS.len());
    }
    if let Some(o) = cfg["notes"].as_object_mut() {
        o.retain(|k, v| v.is_object() && keep(k));
        for v in o.values_mut() {
            v.as_object_mut().unwrap().remove("fingerprint");
        }
    } else {
        cfg.as_object_mut().unwrap().remove("notes");
    }
    if let Some(order) = cfg["order"].as_array_mut() {
        let mut seen = std::collections::HashSet::new();
        order.retain(|s| {
            s.as_str()
                .is_some_and(|v| !v.is_empty() && keep(v) && seen.insert(v.to_owned()))
        });
    } else {
        cfg.as_object_mut().unwrap().remove("order");
    }
}
fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}
pub fn atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!(
        ".Strata-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut f = fs::File::create_new(&temp)?;
    let result = (|| {
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        if unsafe {
            MoveFileExW(
                wide(&temp).as_ptr(),
                wide(path).as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
fn receive<T>(rx: &mut Option<ResultFor<T>>, serial: u64) -> Option<T> {
    match rx.as_ref()?.try_recv() {
        Ok((s, v)) => {
            *rx = None;
            (serial == s).then_some(v)
        }
        Err(TryRecvError::Disconnected) => {
            *rx = None;
            None
        }
        Err(TryRecvError::Empty) => None,
    }
}
// One reusable worker per account. The mailboxes have capacity one and
// there is never a second outstanding request. A detached account drops
// BOTH ends it owns, so a late result cannot enter a new account's stream.
#[derive(Clone, Copy)]
struct Request {
    window: usize,
    frame: usize,
    id: u32,
    kind: usize,
    region: Option<[i32; 4]>,
    nav: access::Navigation,
    avatar: bool,
    enabled: bool,
}
impl Request {
    unsafe fn sample(self, sampler: &mut badge::Sampler) -> vision::Observation {
        let h = self.window as HWND;
        let valid = || pid(h) == self.id && GetParent(h) == self.frame as HWND;
        if valid() {
            let obs = sampler.read(
                h,
                self.kind,
                self.region,
                self.avatar,
                self.nav,
                self.enabled,
            );
            if valid() {
                return obs.unwrap_or_default();
            }
        }
        vision::Observation::default()
    }
}
struct Worker {
    jobs: mpsc::SyncSender<Request>,
    replies: Receiver<vision::Observation>,
}
impl Worker {
    fn start(main: usize) -> Option<Self> {
        let (jobs, rx) = mpsc::sync_channel::<Request>(1);
        let (tx, replies) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("Strata badge".into())
            .spawn(move || {
                let mut sampler = badge::Sampler::default();
                while let Ok(job) = rx.recv() {
                    let sample = unsafe { job.sample(&mut sampler) };
                    if tx.try_send(sample).is_err() {
                        break;
                    }
                    unsafe {
                        PostMessageW(main as _, BADGE, 0, 0);
                    }
                }
            })
            .ok()?;
        Some(Self { jobs, replies })
    }
}
impl Watch {
    fn issue(&mut self, main: usize, job: Request) -> bool {
        if self.pending || self.paused {
            return false;
        }
        if self.worker.is_none() {
            self.worker = Worker::start(main);
        }
        self.last_image = Some(Instant::now());
        if !self
            .worker
            .as_ref()
            .is_some_and(|w| w.jobs.try_send(job).is_ok())
        {
            self.worker = None;
            return false;
        }
        self.pending = true;
        self.image_enabled = job.enabled;
        self.urgent = false;
        if job.avatar {
            self.avatar_misses = self.avatar_misses.saturating_add(1);
            self.last_avatar = self.last_image;
        }
        true
    }
    fn receive_image(&mut self) -> Option<vision::Observation> {
        if !self.pending {
            return None;
        }
        match self.worker.as_ref()?.replies.try_recv() {
            Ok(obs) => {
                self.pending = false;
                (!std::mem::take(&mut self.discard_frame)).then_some(obs)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.stop_worker();
                Some(vision::Observation::default())
            }
        }
    }
    fn stop_worker(&mut self) {
        self.worker = None;
        self.pending = false;
        self.discard_frame = false;
    }
    pub fn refresh_avatar(&mut self) {
        self.last_avatar = None;
        self.avatar_misses = 0;
        self.urgent = true;
    }
    fn set_paused(&mut self, pause: bool, enabled: bool, unread: &mut u32) -> bool {
        if self.paused == pause {
            return false;
        }
        self.paused = pause;
        self.last_image = None;
        self.last_good = None;
        self.first_blank = None;
        self.zero_since = None;
        self.urgent = !pause;
        if pause {
            self.stop_worker();
            self.clear_notices();
            self.tray_job = None;
            self.nav_job = None;
            if enabled {
                self.stale.get_or_insert((*unread, self.unknown));
                *unread = 0;
                self.unknown = false;
            }
        }
        true
    }
}
fn background<T: Send + 'static>(
    main: usize,
    serial: u64,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<ResultFor<T>> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("Strata observer".into())
        .spawn(move || {
            let result = work();
            if tx.send((serial, result)).is_ok() {
                unsafe {
                    PostMessageW(main as _, BADGE, 0, 0);
                }
            }
        })
        .ok()?;
    Some(rx)
}
fn order_with_missing(old: &Value, current: &[String]) -> Vec<String> {
    // Keep detached accounts in their old slots. Transient IDs never leave memory.
    let listed: Vec<_> = current
        .iter()
        .filter(|k| !k.starts_with('~'))
        .cloned()
        .collect();
    let mut live = listed.iter();
    let mut out = vec![];
    for k in old
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if k.starts_with('~') {
            continue;
        }
        if !listed.iter().any(|s| s == k) {
            if !out.iter().any(|s| s == k) {
                out.push(k.to_owned())
            }
        } else if let Some(next) = live.next() {
            out.push(next.clone())
        }
    }
    out.extend(live.cloned());
    out
}

impl App {
    pub fn persist(&self) -> bool {
        let mut copy = self.cfg.clone();
        sanitize(&mut copy);
        let Ok(bytes) = serde_json::to_vec_pretty(&copy) else {
            return false;
        };
        atomic(&self.path, &bytes).is_ok()
    }
    pub fn number(&self, i: usize) -> usize {
        let watch = &self.items[i].watch;
        if watch.display == 0 {
            watch.ordinal
        } else {
            watch.display
        }
    }
    pub fn assign_number(&mut self, i: usize) {
        let kind = self.items[i].c.kind;
        let named = self.cfg["notes"][&self.extra.keys[i]]["name"]
            .as_str()
            .is_some_and(|s| !s.is_empty());
        if named {
            self.items[i].watch.display = 0;
            return;
        }
        if self.items[i].watch.display == 0 {
            self.items[i].watch.display = (1..)
                .find(|n| {
                    !self
                        .items
                        .iter()
                        .any(|v| v.c.kind == kind && v.watch.display == *n)
                })
                .unwrap();
        }
    }
    pub fn start_identity(&self, v: &mut Hosted) -> String {
        let k = v.c.kind;
        let n = (1..)
            .find(|n| {
                !self
                    .items
                    .iter()
                    .any(|h| h.c.kind == k && h.watch.ordinal == *n)
            })
            .unwrap();
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        v.watch.ordinal = n;
        v.watch.serial = serial;
        v.watch.resolved = k >= 4;
        let slot = format!("{k}-{n}");
        if k >= 4 {
            slot
        } else {
            format!("~{k}:{serial}")
        }
    }
    pub unsafe fn apply_order(&mut self) {
        if matches!(self.page, 4 | 5) || self.extra.drag.is_some() {
            self.extra.change_order = true;
            return;
        }
        self.extra.change_order = false;
        let Some(order) = self.cfg["order"].as_array() else {
            self.remember_order();
            return;
        };
        let selected = self.extra.keys.get(self.selected).cloned();
        let rank = |k: &str| {
            order
                .iter()
                .position(|e| e.as_str() == Some(k))
                .unwrap_or(usize::MAX)
        };
        let mut moved = false;
        for i in 1..self.items.len() {
            let mut j = i;
            while j > 0 && rank(&self.extra.keys[j]) < rank(&self.extra.keys[j - 1]) {
                self.items.swap(j, j - 1);
                self.extra.keys.swap(j, j - 1);
                j -= 1;
                moved = true
            }
        }
        if moved {
            self.selected = self
                .extra
                .keys
                .iter()
                .position(|k| Some(k) == selected.as_ref())
                .unwrap_or(0);
            self.hide_tip();
            self.scroll = self.selected;
            self.hits.clear();
            self.extra.focus = None;
        }
        self.remember_order();
    }
    pub unsafe fn reorder(&mut self, from: usize, to: usize) {
        if from >= self.items.len() || to >= self.items.len() || from == to {
            return;
        }
        // A drag may finish while the accessibility worker is still running.
        // Reserve slots now and replace the saved keys when matching completes.
        for i in 0..self.items.len() {
            self.by_slot(i)
        }
        let sel = self.extra.keys[self.selected].clone();
        let item = self.items.remove(from);
        self.items.insert(to, item);
        let key = self.extra.keys.remove(from);
        self.extra.keys.insert(to, key);
        self.selected = self.extra.keys.iter().position(|k| *k == sel).unwrap();
        self.hide_tip();
        self.extra.focus = None;
        self.hits.clear();
        self.cfg["order"] = json!(order_with_missing(&self.cfg["order"], &self.extra.keys));
        self.save();
        self.refresh();
    }
    pub fn remember_order(&mut self) {
        if self.extra.keys.iter().any(|s| s.starts_with('~')) || self.items.is_empty() {
            return;
        }
        let next = json!(order_with_missing(&self.cfg["order"], &self.extra.keys));
        if next != self.cfg["order"] {
            self.cfg["order"] = next;
            self.save();
        }
    }
    pub unsafe fn cancel_drag(&mut self) {
        if self.extra.drag.take().is_some() && GetCapture() == self.h {
            ReleaseCapture();
        }
    }
    fn multiple_profiles(&self, kind: usize) -> bool {
        matches!(kind, 0 | 3)
            && self
                .items
                .iter()
                .filter(|v| v.c.kind == kind)
                .nth(1)
                .is_some()
    }

    // When a second instance makes a previously unambiguous slot unsafe,
    // release inherited settings. A deliberate edit on this live window
    // still belongs to that window. Saved records are left untouched.
    unsafe fn isolate_inherited(&mut self, i: usize) {
        let old = self.extra.keys[i].clone();
        let v = &self.items[i];
        if v.watch.edited || old.starts_with('~') {
            return;
        }
        let temporary = format!("~{}:{}", v.c.kind, v.watch.serial);
        self.release_key(&old);
        self.extra.keys[i] = temporary;
        self.assign_number(i);
        self.extra.change_order = true;
        self.hide_tip();
    }

    pub(crate) unsafe fn recheck_slots(&mut self, kind: usize) {
        if !self.multiple_profiles(kind) {
            return;
        }
        for i in 0..self.items.len() {
            let id = &self.extra.keys[i];
            if self.items[i].c.kind == kind && id.contains('-') && self.cfg["notes"][id].is_object()
            {
                self.isolate_inherited(i);
            }
        }
    }

    pub unsafe fn by_slot(&mut self, i: usize) {
        let old = self.extra.keys[i].clone();
        if !old.starts_with('~') {
            return;
        }
        let kind = self.items[i].c.kind;
        let id = format!("{}-{}", kind, self.items[i].watch.ordinal);
        if self.items[i].watch.ambiguous
            || (self.multiple_profiles(kind) && self.cfg["notes"][&id].is_object())
            || self.extra.keys.contains(&id)
        {
            return;
        }
        self.release_key(&old);
        if let Some(notes) = self.cfg["notes"].as_object_mut() {
            if let Some(v) = notes.remove(&old) {
                notes.insert(id.clone(), v);
                self.save()
            }
        }
        self.extra.keys[i] = id.clone();
        self.assign_number(i);
        self.bind(&id, shortcuts::code(&self.cfg["notes"][&id]["key"]));
        self.extra.change_order = true;
    }
    pub unsafe fn resolve(&mut self, i: usize, profile: access::PublicProfile) {
        let id = profile.id;
        let item = &mut self.items[i];
        item.watch.region = profile.region;
        item.watch.resolved = true;
        let kind = item.c.kind;
        if kind >= 4 {
            return;
        }
        item.watch.profile_id = Some(id.clone());
        let legacy = format!("{}-{}", kind, item.watch.ordinal);
        let just_edited = item.watch.edited;
        if let Some(other) = self.items.iter().enumerate().position(|(j, v)| {
            j != i && (v.watch.profile_id.as_ref() == Some(&id) || self.extra.keys[j] == id)
        }) {
            for slot in [other, i] {
                self.items[slot].watch.ambiguous = true;
                self.isolate_inherited(slot);
            }
            return;
        }
        if self.extra.keys[i] == id || self.items[i].watch.ambiguous {
            return;
        }
        // A legacy slot is a position, never proof that the newly observed
        // identity owns its nickname or shortcut. Preserve it in place for
        // single-client use, but do not migrate it to a different identity.
        if !just_edited
            && !self.multiple_profiles(kind)
            && self.cfg["notes"][&legacy].is_object()
            && !self.cfg["notes"][&id].is_object()
        {
            self.by_slot(i);
            return;
        }
        let old = self.extra.keys[i].clone();
        let old_note = self.cfg["notes"][&old].clone();
        self.release_key(&old);
        self.extra.keys[i] = id.clone();
        if just_edited && old_note.is_object() {
            let notes = self.cfg["notes"].as_object_mut().unwrap();
            notes.remove(&old);
            notes.insert(id.clone(), old_note.clone());
        }
        let mut moved = false;
        if let Some(order) = self.cfg["order"].as_array_mut() {
            if order.iter().any(|e| e.as_str() == Some(&old)) {
                order.retain(|e| e.as_str() != Some(&id));
                for k in order.iter_mut() {
                    if k.as_str() == Some(&old) {
                        *k = json!(id);
                        moved = true
                    }
                }
            }
        }
        if old_note.is_object() || moved {
            self.save()
        }
        self.assign_number(i);
        self.bind(&id, shortcuts::code(&self.cfg["notes"][&id]["key"]));
        self.extra.change_order = true;
    }
    // Feed both main-HWND and process-scoped native notifications into
    // the same worker. A generic tooltip or an arbitrary title change is
    // never proof of an unread message.
    pub(crate) unsafe fn badge_event(&mut self, msg: u32, key: usize, source: HWND) {
        if !self.on("badge") || self.extra.presence.hidden.is_some() || source.is_null() {
            return;
        }
        let popup = msg == COMPANION;
        let Some(index) = self.items.iter().position(|v| {
            if popup {
                v.accepts_companion(key, source)
            } else {
                v.watches(key, source)
            }
        }) else {
            return;
        };
        let c = &self.items[index].c;
        let mut notice = false;
        if popup {
            let class = detect::class(source);
            match (c.kind, class.as_str()) {
                (4, "WeWorkNewTipsWindow") => {
                    // Only one hosted account may own this signal. Limit
                    // the provisional indicator to a visible native popup.
                    let mut r: RECT = zeroed();
                    notice = GetAncestor(source, GA_ROOT) == source
                        && IsWindowVisible(source) != 0
                        && GetWindowRect(source, &mut r) != 0
                        && r.right > r.left
                        && r.bottom > r.top
                        && self.items.iter().filter(|v| v.c.pid == c.pid).count() == 1;
                }
                (3, "UIToastWnd") => {}
                _ => return,
            }
        }
        let now = Instant::now();
        if self.extra.memory.low(now) {
            return;
        }
        let item = &mut self.items[index];
        if !item.c.valid() || GetParent(item.c.h) != item.frame || item.watch.paused {
            return;
        }
        let parked = item.parked();
        let watch = &mut item.watch;
        watch.urgent = true;
        watch.burst_until = Some(now + Duration::from_millis(470));
        let mut paint = false;
        if parked {
            if item.unread == 0 {
                if notice {
                    paint = watch.show_notice(now);
                }
                if msg != DIRTY_BADGE {
                    watch.check_icon = true;
                }
            }
            // A second change during the redraw cooldown still needs a
            // trailing refresh. Consume it on the regular sample loop.
            watch.rail_due = true;
            watch.refresh_rail(&item.c, item.frame, now, Duration::from_millis(400));
        }
        if paint {
            self.queue_badges();
        }
        self.poll_due();
    }
    // Wake at the nearest account deadline. A completed job wakes the loop
    // itself. No fast periodic timer is needed for an empty host, paused
    // accounts or while all workers are busy.
    pub(crate) unsafe fn arm_badges(&mut self) {
        let now = Instant::now();
        let next = if self.on("badge")
            && self.extra.presence.hidden.is_none()
            && self.items.iter().filter(|v| v.watch.pending).count() < 5
        {
            self.items
                .iter()
                .filter(|v| supported(v.c.kind) && !v.watch.pending && !v.watch.paused)
                .map(|v| {
                    let w = &v.watch;
                    w.last_image.map_or(now, |t| t + w.interval(v.c.kind))
                })
                .min()
        } else {
            None
        };
        if let Some(deadline) = next {
            if self
                .extra
                .observer_timer
                .is_some_and(|old| old <= deadline && old > now)
            {
                return;
            }
            let delay = deadline
                .saturating_duration_since(now)
                .as_nanos()
                .div_ceil(1_000_000)
                .clamp(10, 2000) as u32;
            self.extra.observer_timer = (SetTimer(self.h, 3, delay, None) != 0).then_some(deadline);
        } else if self.extra.observer_timer.take().is_some() {
            KillTimer(self.h, 3);
        }
    }
    pub unsafe fn poll_due(&mut self) {
        if self.extra.observer_timer.take().is_some() {
            KillTimer(self.h, 3);
        }
        if !self.on("badge") || self.extra.presence.hidden.is_some() {
            return;
        }
        if self.items.iter().any(|v| {
            let w = &v.watch;
            supported(v.c.kind)
                && !w.pending
                && !w.paused
                && w.last_image
                    .is_none_or(|t| t.elapsed() >= w.interval(v.c.kind))
        }) {
            self.poll_clients();
        } else {
            self.arm_badges();
        }
    }
    pub unsafe fn poll_clients(&mut self) {
        let main = self.h as usize;
        let enabled = self.on("badge");
        let now = Instant::now();
        let low = !self.items.is_empty() && self.extra.memory.low(now);
        let mut changed = false;
        let mut badge_changed = false;
        let mut tray_changed = false;
        let mut active_images = self.items.iter().filter(|v| v.watch.pending).count();
        let mut active_profiles = self
            .items
            .iter()
            .filter(|v| v.watch.profile.is_some())
            .count();
        let busy = matches!(self.page, 4 | 5) || self.extra.drag.is_some();
        for i in 0..self.items.len() {
            if self.extra.presence.hidden.is_some() {
                return;
            }
            if !self.items[i].c.valid() {
                continue;
            }
            let id = self.items[i].c.pid;
            let h = self.items[i].c.h as usize;
            let kind = self.items[i].c.kind;
            let frame = self.items[i].frame as usize;
            if GetParent(h as _) as usize != frame {
                continue;
            }
            if !supported(kind) {
                continue;
            }
            let v = &mut self.items[i];
            let pause = low || v.watch.growth.suspended(id, now);
            if v.watch.set_paused(pause, enabled, &mut v.unread) {
                changed = true;
                tray_changed = true;
                if pause {
                    self.extra.icons_state.release(id);
                }
            }
            if pause {
                continue;
            }
            let once = self.items.iter().filter(|v| v.c.pid == id).count() == 1;
            let unique = self.items.iter().filter(|v| v.c.kind == kind).count() == 1;
            let serial = self.items[i].watch.serial;
            if !busy {
                if let Some(profile) = receive(&mut self.items[i].watch.profile, serial) {
                    if let Some(profile) = profile {
                        self.resolve(i, profile)
                    } else {
                        self.by_slot(i)
                    }
                    changed = true;
                } else if self.extra.keys[i].starts_with('~')
                    && self.items[i]
                        .watch
                        .last_profile
                        .is_some_and(|s| s.elapsed().as_secs() > 2)
                {
                    self.by_slot(i);
                    changed = true;
                }
            }
            let avatar = self.cfg["notes"][&self.extra.keys[i]]["mode"]
                .as_u64()
                .unwrap_or(0)
                == 0;
            let v = &mut self.items[i];
            let parked = v.parked();
            let watch = &mut v.watch;
            watch.client_scale(GetDpiForWindow(v.c.h));
            badge_changed |= watch.expire_notice(now, parked, v.unread != 0);
            if let Some(Some(n)) = receive(&mut watch.nav_job, serial) {
                watch.nav = n
            }
            if enabled
                && kind != 0
                && watch.nav_job.is_none()
                && watch.last_nav.is_none_or(|t| t.elapsed().as_secs() >= 15)
            {
                watch.last_nav = Some(Instant::now());
                watch.nav_job = background(main, serial, move || access::navigation(h as _, id));
            }
            let had_job = watch.pending;
            let received = watch.receive_image();
            if had_job && !watch.pending {
                active_images = active_images.saturating_sub(1);
            }
            if let Some(obs) = received {
                if enabled && watch.image_enabled {
                    #[cfg(test)]
                    watch.samples.push((obs.count, obs.unknown));
                    let was_reliable = watch.reliable();
                    let updated = watch.observe(&mut v.unread, obs.count, obs.unknown);
                    badge_changed |= updated;
                    if updated && kind == 0 && v.unread != 0 && watch.reliable() {
                        self.extra.icons_state.reapply(id);
                    }
                    if was_reliable != watch.reliable() {
                        tray_changed = true;
                        if obs.count.is_none() {
                            self.extra.icons_state.release(id);
                        }
                    }
                    if !parked {
                        watch.rail_due = false;
                    } else if watch.rail_due {
                        watch.refresh_rail(&v.c, v.frame, now, Duration::from_millis(400));
                    } else {
                        // WeCom may keep presenting an old but readable zero
                        // without a WinEvent. Only refresh its small message row.
                        let wait = Duration::from_millis(match (kind, v.unread) {
                            (4, 0) => 1100,
                            (4, _) => 2400,
                            (_, 0) => 1600,
                            _ => 4800,
                        });
                        if watch
                            .unchanged_since
                            .or(watch.first_blank)
                            .is_some_and(|t| now.saturating_duration_since(t) >= wait)
                        {
                            watch.refresh_rail(&v.c, v.frame, now, wait);
                        }
                    }
                    if v.unread > 0 && obs.count.is_some() {
                        watch.expire_notice(now, parked, true);
                        watch.check_icon = false;
                        watch.tray_job = None;
                    } else if (obs.count.is_none() || watch.check_icon)
                        && once
                        && watch.tray_job.is_none()
                        && watch
                            .last_tray
                            .is_none_or(|t| t.elapsed() >= Duration::from_secs(3))
                    {
                        watch.check_icon = false;
                        watch.last_tray = Some(Instant::now());
                        watch.tray_job = background(main, serial, move || {
                            let unique =
                                unique && kind != 0 && !scan(false).iter().any(|c| c.kind == kind);
                            badge::tray_hint(h as _, id, frame as _, kind, unique)
                        });
                    }
                }
                if avatar && !obs.avatar.is_empty() {
                    watch.avatar_misses = 0;
                    if v.avatar != obs.avatar {
                        v.avatar = obs.avatar;
                        changed = true
                    }
                }
            }
            if let Some(Some(count)) = receive(&mut watch.tray_job, serial) {
                // A tray icon may blink late or disappear. It is a hint,
                // never proof of zero or authority to open a conversation.
                if enabled && once && parked && v.unread == 0 && count > 0 {
                    badge_changed |= watch.show_notice(now);
                }
            }
            if !watch.resolved
                && watch.profile.is_none()
                && active_profiles < 3
                && watch.last_profile.is_none_or(|t| {
                    t.elapsed() >= Duration::from_secs(if watch.tries < 3 { 4 } else { 60 })
                })
            {
                watch.profile = background(main, serial, move || access::profile(h as _, id, kind));
                watch.last_profile = Some(Instant::now());
                watch.tries = watch.tries.saturating_add(1);
                active_profiles += 1;
            }
            if enabled
                && watch.image_enabled
                && watch.pending
                && watch.stale.is_none()
                && watch
                    .last_image
                    .is_some_and(|t| t.elapsed() >= Duration::from_secs(12))
            {
                watch.first_blank = watch.last_image;
                badge_changed |= watch.observe(&mut v.unread, None, false);
            }
            if watch.pending || active_images >= 5 {
                continue;
            }
            // A cached avatar can be refreshed on a later normal sample or
            // after activation. Never wake a disabled badge loop for it.
            let avatar_due = avatar
                && watch.last_avatar.is_none_or(|t| {
                    if v.avatar.is_empty() {
                        let retry = match watch.avatar_misses {
                            0 | 1 => 350,
                            2 => 1100,
                            _ => 4000,
                        };
                        t.elapsed() >= Duration::from_millis(retry)
                    } else {
                        t.elapsed() >= Duration::from_secs(30) && (enabled || watch.urgent)
                    }
                });
            if !enabled && !avatar_due {
                watch.stop_worker();
                continue;
            }
            if enabled
                && watch
                    .last_image
                    .is_some_and(|t| t.elapsed() < watch.interval(kind))
            {
                continue;
            }
            let job = Request {
                window: h,
                frame,
                id,
                kind,
                region: watch.region,
                nav: watch.nav,
                avatar: avatar_due,
                enabled,
            };
            if watch.issue(main, job) {
                active_images += 1;
            }
        }
        self.arm_badges();
        if tray_changed && self.tray && self.on("combine_tray") {
            self.extra.icons_state.recheck();
            self.sync_tray_icons(false);
        }
        if self.extra.change_order && !busy {
            self.apply_order();
            changed = true
        }
        if changed || badge_changed {
            self.alerts(false);
            if changed {
                self.refresh()
            } else {
                self.queue_badges();
            }
        }
    }
}

#[test]
fn moving_a_client_discards_its_old_pixels_not_its_unread_state() {
    let mut watch = Watch::default();
    let mut unread = 0;
    watch.client_scale(192);
    assert!(watch.observe(&mut unread, Some(6), false));
    watch.nav.message = Some([0, 54, 146, 86]);
    watch.last_nav = Some(Instant::now());
    watch.last_avatar = Some(Instant::now());
    watch.last_image = Some(Instant::now());
    let (jobs, _rx) = mpsc::sync_channel(1);
    let (tx, replies) = mpsc::sync_channel(1);
    watch.worker = Some(Worker { jobs, replies });
    watch.pending = true;
    tx.send(vision::Observation {
        count: Some(0),
        avatar: vec![0x777777; 1600],
        ..Default::default()
    })
    .unwrap();
    watch.client_scale(192);
    assert!(!watch.discard_frame && watch.last_avatar.is_some());
    watch.client_scale(96);
    assert!(watch.receive_image().is_none());
    assert!(watch.worker.is_some() && !watch.pending && !watch.discard_frame);
    assert!(watch.nav.message.is_none() && watch.last_nav.is_none());
    assert!(watch.urgent && watch.rail_due && watch.last_avatar.is_none());
    assert!(!watch.observe(&mut unread, Some(0), false));
    assert!(watch.reliable() && watch.stale.is_none() && unread == 6);
    watch.zero_since = Some(Instant::now() - Duration::from_millis(200));
    assert!(!watch.observe(&mut unread, None, false));
    assert!(!watch.observe(&mut unread, Some(0), false));
    assert_eq!(unread, 6);
    watch.zero_since = Some(Instant::now() - Duration::from_millis(200));
    assert!(watch.observe(&mut unread, Some(0), false));
    assert_eq!(unread, 0);
    watch.client_scale(192);
    assert!(watch.observe(&mut unread, Some(3), false));
    assert_eq!(unread, 3);
    assert!(!watch.confirm_zero);
}

#[test]
fn initial_zero_waits_for_a_second_paint_and_positive_is_immediate() {
    let mut w = Watch::default();
    let mut count = 0;
    assert!(w.observe(&mut count, Some(0), false));
    assert!(
        !w.reliable(),
        "first paint cannot authorize hiding the client's tray"
    );
    assert_eq!(w.stale, Some((0, false)));
    assert!(w.observe(&mut count, Some(12), false));
    assert!(w.reliable() && w.stale.is_none());
    assert_eq!(count, 12);
    assert!(w.observe(&mut count, Some(0), false));
    assert!(w.reliable() && count == 0);
    w.reset_badge();
    assert!(w.observe(&mut count, None, false));
    assert!(!w.reliable() && w.stale.is_some());
    w.observe(&mut count, Some(0), false);
    assert!(!w.reliable());
}

#[test]
fn confirmed_initial_zero_requires_separate_valid_frames() {
    let mut w = Watch::default();
    let mut n = 0;
    assert!(w.observe(&mut n, Some(0), false));
    assert!(w.rail_due && !w.reliable());
    w.zero_since = Some(Instant::now() - Duration::from_millis(300));
    w.observe(&mut n, None, false);
    assert!(!w.reliable());
    w.observe(&mut n, Some(0), false);
    assert!(!w.reliable());
    w.zero_since = Some(Instant::now() - Duration::from_millis(300));
    assert!(w.observe(&mut n, Some(0), false));
    assert!(w.reliable() && w.stale.is_none() && n == 0);
    w.set_paused(true, true, &mut n);
    w.set_paused(false, true, &mut n);
    w.observe(&mut n, Some(0), false);
    assert!(!w.reliable());
    w.observe(&mut n, Some(1), true);
    assert!(w.reliable() && n == 1 && w.unknown);
}

#[test]
fn pause_discards_results_and_only_a_fresh_sample_restores_reliability() {
    let mut watch = Watch::default();
    let mut unread = 0;
    assert!(watch.observe(&mut unread, Some(11), false));
    assert!(watch.reliable());
    let (jobs, _rx) = mpsc::sync_channel(1);
    let (tx, replies) = mpsc::sync_channel(1);
    watch.worker = Some(Worker { jobs, replies });
    watch.pending = true;
    tx.send(vision::Observation::default()).unwrap();
    assert!(watch.set_paused(true, true, &mut unread));
    assert_eq!(watch.stale, Some((11, false)));
    assert_eq!(unread, 0);
    assert!(watch.worker.is_none() && !watch.pending);
    assert!(watch.receive_image().is_none() && !watch.reliable());
    assert!(watch.set_paused(false, true, &mut unread));
    assert!(watch.urgent && !watch.reliable());
    assert!(watch.observe(&mut unread, Some(2), false));
    assert!(watch.stale.is_none() && watch.reliable());
    assert_eq!(unread, 2);
}

#[test]
fn cadence_adapts_to_idle_events_and_missing_pixels() {
    let mut watch = Watch::default();
    let mut count = 0;
    watch.observe(&mut count, Some(1), false);
    assert_eq!(watch.interval(0).as_millis(), 100);
    watch.unchanged_since = Some(Instant::now() - Duration::from_secs(6));
    watch.observe(&mut count, Some(1), false);
    assert_eq!(watch.interval(0).as_millis(), 145);
    watch.age_blank();
    assert_eq!(watch.interval(0).as_millis(), 650);
    watch.urgent = true;
    assert_eq!(watch.interval(0).as_millis(), 45);
    watch.urgent = false;
    watch.observe(&mut count, Some(2), false);
    assert_eq!(watch.interval(0).as_millis(), 100);
    assert_eq!(watch.interval(4).as_millis(), 125);
}

#[test]
fn provisional_dot_is_bounded_and_never_confirms_a_count() {
    let now = Instant::now();
    let mut w = Watch::default();
    let mut count = 0;
    assert!(w.show_notice(now));
    assert!(w.provisional());
    assert!(!w.observe(&mut count, Some(0), false));
    assert_eq!(count, 0);
    assert!(!w.expire_notice(now, true, false));
    assert!(w.expire_notice(now + Duration::from_secs(8), true, false));
    w.show_notice(now);
    assert!(w.expire_notice(now, false, false));
    w.show_notice(now);
    w.set_paused(true, true, &mut count);
    assert!(!w.provisional());
    w.reset_badge();
    assert!(w.notice_until.is_none() && !w.check_icon);
}
#[test]
fn preserve_hidden_order() {
    assert_eq!(
        order_with_missing(
            &json!(["0-a", "2-1", "0-b"]),
            &["0-b".into(), "~0:4".into(), "0-a".into(), "4-1".into()]
        ),
        vec!["0-b", "2-1", "0-a", "4-1"]
    );
}
#[test]
fn stale_workers_and_private_fields() {
    let (tx, rx) = mpsc::channel();
    tx.send((8, 44)).unwrap();
    let mut r = Some(rx);
    assert_eq!(receive(&mut r, 9), None);
    assert!(r.is_none());
    let mut c = json!({"notes":{"~0:1":{"name":"temporary"},"0-1":{"fingerprint":10,"name":"记忆"},"bad":"no"}});
    sanitize(&mut c);
    assert_eq!(c, json!({"notes":{"0-1":{"name":"记忆"}}}));
}

#[test]
fn transient_blank_is_not_read_or_a_navigation_target() {
    let mut w = Watch::default();
    let mut count = 0;
    for (n, dot) in [(27, false), (1, true), (100, false)] {
        assert!(w.observe(&mut count, Some(n), dot));
        for _ in 0..3 {
            assert!(!w.observe(&mut count, None, false));
            assert_eq!((count, w.unknown), (n, dot));
            assert!(w.stale.is_none());
        }
        w.age_blank();
        assert!(w.observe(&mut count, None, false));
        assert_eq!(w.stale, Some((n, dot)));
        assert_eq!(count, 0);
        assert!(!w.observe(&mut count, None, false));
        assert_eq!(w.stale, Some((n, dot)));
        assert!(w.observe(&mut count, Some(0), false));
        assert!(w.stale.is_none() && !w.unknown && count == 0);
    }
    for _ in 0..4 {
        w.observe(&mut count, None, false);
    }
    assert!(w.stale.is_none());
    w.age_blank();
    assert!(w.observe(&mut count, None, false));
    assert_eq!(w.stale, Some((0, false)));
    w.reset_badge();
    assert!(w.stale.is_none());
}
