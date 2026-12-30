use super::*;
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender, TryRecvError},
        Arc,
    },
    time::Instant,
};
use windows_sys::Win32::Networking::WinHttp::*;
mod origin;
use origin::Origin;

pub const LOCAL: &str = env!("CARGO_PKG_VERSION");
pub const MAX: u64 = 48 * 1024 * 1024;
const MANIFEST_LIMIT: u64 = 16 * 1024;
// Keep the known rejected file blocked for both local and online upgrades.
const QUARANTINED_ASSET: &str = "662b8f9c370dec0396dedbc02113dd96ba00239a96ad0d22f82bde2860d7bcbc";
pub type Result<T> = std::result::Result<T, &'static str>;
const BASE_URL: Option<&str> = option_env!("STRATA_UPDATE_BASE_URL");

pub const fn configured() -> bool {
    matches!(BASE_URL, Some(url) if !url.is_empty())
}

fn channel() -> Option<Origin<'static>> {
    BASE_URL.and_then(origin::parse)
}

pub fn version(tag: &str) -> Option<[u32; 3]> {
    let tag = tag.strip_prefix('v').unwrap_or(tag);
    let mut fields = tag.split('.');
    let mut v = [0; 3];
    for n in &mut v {
        let part = fields.next()?;
        if part.is_empty() || part.len() > 6 || part.bytes().any(|c| !c.is_ascii_digit()) {
            return None;
        }
        *n = part.parse().ok()?;
    }
    fields.next().is_none().then_some(v)
}
pub fn sha(s: &str) -> Option<String> {
    let s = s.strip_prefix("sha256:").unwrap_or(s);
    (s.len() == 64 && s.bytes().all(|v| v.is_ascii_hexdigit())).then(|| s.to_ascii_lowercase())
}
#[derive(Clone, Debug)]
pub struct Asset {
    pub size: u64,
    pub digest: String,
}
#[derive(Clone, Debug)]
struct Release {
    version: String,
    asset: Asset,
}
impl Release {
    fn newer(&self) -> bool {
        matches!((version(&self.version), version(LOCAL)), (Some(remote), Some(current)) if remote > current)
    }
    fn file_path(&self) -> String {
        format!("{}/Strata.exe", self.version)
    }
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    product: String,
    platform: String,
    version: String,
    file: String,
    size: u64,
    sha256: String,
}
fn parse_release(bytes: &[u8]) -> Option<Release> {
    if bytes.len() as u64 > MANIFEST_LIMIT {
        return None;
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let manifest: Manifest = serde_json::from_slice(bytes).ok()?;
    let [major, minor, patch] = version(&manifest.version)?;
    let digest = sha(&manifest.sha256)?;
    if manifest.product != "Strata"
        || manifest.platform != "windows-x64"
        || manifest.file != "Strata.exe"
        || manifest.version != format!("{major}.{minor}.{patch}")
        || !(65536..=MAX).contains(&manifest.size)
        || digest == QUARANTINED_ASSET
    {
        return None;
    }
    Some(Release {
        version: manifest.version,
        asset: Asset {
            size: manifest.size,
            digest,
        },
    })
}
struct Http(*mut c_void);
impl Http {
    fn new(h: *mut c_void) -> Result<Self> {
        if h.is_null() {
            Err("网络请求失败")
        } else {
            Ok(Self(h))
        }
    }
}
impl Drop for Http {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
unsafe fn request(origin: Origin<'_>, name: &str) -> Result<(Http, Http, Http)> {
    let path = format!("{}/{name}", origin.directory);
    let user = w(&format!("Strata/{LOCAL}"));
    let session = Http::new(WinHttpOpen(
        user.as_ptr(),
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        null(),
        null(),
        0,
    ))?;
    if WinHttpSetTimeouts(session.0, 4500, 6000, 8000, 9000) == 0 {
        return Err("设置连接超时失败");
    }
    let conn = Http::new(WinHttpConnect(
        session.0,
        w(origin.host).as_ptr(),
        origin.port,
        0,
    ))?;
    let request = Http::new(WinHttpOpenRequest(
        conn.0,
        w("GET").as_ptr(),
        w(&path).as_ptr(),
        null(),
        null(),
        null(),
        WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
    ))?;
    // Never follow an external location or forward login credentials.
    let options =
        WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION;
    if WinHttpSetOption(
        request.0,
        WINHTTP_OPTION_DISABLE_FEATURE,
        &options as *const _ as _,
        size_of::<u32>() as u32,
    ) == 0
    {
        return Err("无法设置更新请求");
    }
    if WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
        || WinHttpReceiveResponse(request.0, null_mut()) == 0
    {
        return Err("无法连接发布服务");
    }
    let mut code = 0u32;
    let mut bytes = 4u32;
    if WinHttpQueryHeaders(
        request.0,
        WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
        null(),
        &mut code as *mut _ as _,
        &mut bytes,
        null_mut(),
    ) == 0
        || code != 200
    {
        return Err("发布服务暂不可用");
    }
    Ok((request, conn, session))
}
unsafe fn fetch(
    origin: Origin<'_>,
    path: &str,
    max: u64,
    stop: &AtomicBool,
    tx: Option<&Sender<Event>>,
) -> Result<Vec<u8>> {
    if stop.load(Ordering::Relaxed) {
        return Err("已取消");
    }
    let (req, _con, _session) = request(origin, path)?;
    read_stream(max, stop, tx, |buf| {
        let mut n = 0;
        if WinHttpReadData(req.0, buf.as_mut_ptr() as _, buf.len() as u32, &mut n) == 0 {
            return Err("读取下载数据失败");
        }
        Ok(n as usize)
    })
}
fn read_stream(
    max: u64,
    stop: &AtomicBool,
    tx: Option<&Sender<Event>>,
    mut read: impl FnMut(&mut [u8]) -> Result<usize>,
) -> Result<Vec<u8>> {
    let mut buf = [0u8; 65536];
    let mut bytes = vec![];
    let mut pct = 0;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err("已取消");
        }
        let n = read(&mut buf)?;
        if stop.load(Ordering::Relaxed) {
            return Err("已取消");
        }
        if n == 0 {
            break;
        }
        if n > buf.len() || bytes.len() as u64 + n as u64 > max {
            return Err("下载文件超出声明大小");
        }
        bytes.extend_from_slice(&buf[..n]);
        if let Some(tx) = tx {
            let p = bytes.len() as u64 * 100 / max;
            if pct != p {
                pct = p;
                tx.send(Event::Progress(p)).map_err(|_| "已取消")?;
            }
        }
    }
    if stop.load(Ordering::Relaxed) {
        return Err("已取消");
    }
    Ok(bytes)
}
fn check(origin: Origin<'_>, stop: &AtomicBool) -> Result<Release> {
    let bytes = unsafe { fetch(origin, "latest.json", MANIFEST_LIMIT, stop, None) }?;
    parse_release(&bytes).ok_or("Strata 更新信息无效")
}

pub fn verify(bytes: &[u8], asset: &Asset) -> Result<()> {
    if asset.digest == QUARANTINED_ASSET {
        return Err("升级包已停用");
    }
    if bytes.len() as u64 != asset.size || !(65536..=MAX).contains(&asset.size) {
        return Err("文件大小不符");
    }
    if format!("{:x}", Sha256::digest(bytes)) != asset.digest {
        return Err("SHA-256 校验失败");
    }
    if !bytes.starts_with(b"MZ") {
        return Err("文件不是 Windows 程序");
    }
    let pos = u32::from_le_bytes(bytes[60..64].try_into().unwrap()) as usize;
    let pe = bytes.get(pos..pos + 32).ok_or("PE 头损坏")?;
    if &pe[..6] != b"PE\0\0\x64\x86" || pe[24..26] != [11, 2] || pe[23] & 32 != 0 || pe[22] & 2 == 0
    {
        return Err("需要 Windows x64 EXE");
    }
    Ok(())
}
enum Event {
    Check(Result<Release>),
    Progress(u64),
    Ready(Result<Vec<u8>>),
}
struct Job {
    rx: Receiver<Event>,
    stop: Arc<AtomicBool>,
    auto: bool,
}
impl Job {
    fn next_event(&self) -> std::result::Result<Event, TryRecvError> {
        let mut event = self.rx.try_recv()?;
        // The UI pumps at 100 ms intervals. Drain consecutive progress reports
        // so a completed download never waits behind up to 100 old ticks.
        while matches!(event, Event::Progress(_)) {
            match self.rx.try_recv() {
                Ok(next) => event = next,
                Err(TryRecvError::Empty) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(event)
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed)
    }
}
pub struct State {
    since: Instant,
    next: u64,
    job: Option<Job>,
    pub message: String,
    release: Option<Release>,
}
const FIRST: u64 = 30;
const PERIOD: u64 = 3600;
fn due(t: u64, next: &mut u64) -> bool {
    if t < *next {
        return false;
    }
    *next = (t / PERIOD + 1) * PERIOD;
    true
}
impl Default for State {
    fn default() -> Self {
        Self {
            since: Instant::now(),
            next: FIRST,
            job: None,
            message: String::new(),
            release: None,
        }
    }
}
impl State {
    pub fn running(&self) -> bool {
        self.job.is_some()
    }
    pub fn available(&self) -> bool {
        self.release.is_some()
    }
    pub fn label(&self) -> &'static str {
        if self.running() {
            "取消"
        } else if self.available() {
            "立即更新"
        } else {
            "检查更新"
        }
    }
    fn accept(&mut self, result: Result<Release>) {
        self.release = None;
        self.message = match result {
            Ok(r) if r.newer() => {
                let message = format!("发现新版本 v{}", r.version);
                self.release = Some(r);
                message
            }
            Ok(_) => "已是最新版本".into(),
            Err(e) => e.into(),
        }
    }
    fn cancel(&mut self) {
        self.job = None;
        self.message = "已取消".into();
    }
    pub fn toggle_auto(&mut self, on: bool) {
        if on {
            self.since = Instant::now();
            self.next = FIRST;
        } else if self.job.as_ref().is_some_and(|j| j.auto) {
            self.cancel();
        }
    }
    fn begin(&mut self, auto: bool, message: &str) -> (Sender<Event>, Arc<AtomicBool>) {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.job = Some(Job {
            rx,
            stop: stop.clone(),
            auto,
        });
        self.message = message.into();
        (tx, stop)
    }
    fn start(&mut self, auto: bool) {
        let Some(origin) = channel() else { return };
        if self.running() {
            return;
        }
        let (tx, stop) = self.begin(auto, "正在检查更新…");
        std::thread::spawn(move || {
            let _ = tx.send(Event::Check(check(origin, &stop)));
        });
    }
    fn download(&mut self, release: Release) {
        let Some(origin) = channel() else { return };
        if !release.newer() || self.running() {
            return;
        }
        let (tx, stop) = self.begin(false, "正在下载…");
        std::thread::spawn(move || {
            let result = unsafe {
                fetch(
                    origin,
                    &release.file_path(),
                    release.asset.size,
                    &stop,
                    Some(&tx),
                )
            }
            .and_then(|bytes| {
                verify(&bytes, &release.asset)?;
                Ok(bytes)
            });
            let _ = tx.send(Event::Ready(result));
        });
    }
    fn schedule(&mut self, enabled: bool) {
        if configured()
            && enabled
            && due(self.since.elapsed().as_secs(), &mut self.next)
            && !self.running()
        {
            self.start(true)
        }
    }
}
impl App {
    pub fn recheck(&mut self) {
        self.extra.updates.start(false)
    }
    pub fn check_action(&mut self) {
        let s = &mut self.extra.updates;
        if s.running() {
            s.cancel();
        } else if let Some(r) = s.release.clone() {
            s.download(r);
        } else {
            s.start(false)
        }
    }
    pub unsafe fn pump_updates(&mut self) {
        if !configured() {
            return;
        }
        let enabled = self.on("updates");
        let s = &mut self.extra.updates;
        s.schedule(enabled);
        let Some(job) = s.job.as_ref() else { return };
        let event = match job.next_event() {
            Ok(x) => x,
            Err(TryRecvError::Empty) => return,
            Err(_) => {
                s.job = None;
                s.message = "更新任务中断".into();
                self.refresh();
                return;
            }
        };
        let mut package = None;
        match event {
            Event::Progress(n) => {
                s.message = format!("正在下载 {n}%");
            }
            Event::Check(result) => {
                s.job = None;
                s.accept(result);
            }
            Event::Ready(result) => {
                s.job = None;
                match result {
                    Err(e) => s.message = e.into(),
                    Ok(bytes) => {
                        if let Some(r) = &s.release {
                            s.message = format!("发现新版本 v{}", r.version);
                            package = Some((bytes, r.version.clone()));
                        }
                    }
                }
            }
        }
        self.refresh();
        if let Some((bytes, tag)) = package {
            self.install_package(&bytes, Some(&tag))
        }
    }
}
#[cfg(test)]
fn metadata(v: &str) -> Value {
    json!({"product": "Strata", "platform": "windows-x64", "version": v,
        "file":"Strata.exe", "size":120000, "sha256":"c".repeat(64)})
}

#[test]
fn validate_metadata() {
    assert!(version("v0.4.10") > version("0.4.5"));
    for bad in ["v0.3.0/../x", "v1.2.3-beta", ".4.5", "v1.1", "1.1.1.0"] {
        assert!(version(bad).is_none())
    }
    let test = |m: &Value| parse_release(&serde_json::to_vec(m).unwrap());
    let r = test(&metadata(LOCAL)).unwrap();
    assert_eq!(r.asset.size, 120000);
    assert_eq!(r.file_path(), format!("{LOCAL}/Strata.exe"));
    assert!(!r.newer());
    for (key, value) in [
        ("product", json!("AnotherApp")),
        ("platform", json!("windows-arm64")),
        ("file", json!("Other.exe")),
        ("version", json!("../1.4.6")),
        ("version", json!("v0.4.5")),
        ("version", json!("0.04.5")),
        ("version", json!("1.0.0-beta")),
        ("size", json!(0)),
        ("size", json!(MAX + 1)),
        ("sha256", json!("fake")),
        ("sha256", json!(QUARANTINED_ASSET)),
        ("url", json!("https://elsewhere.invalid/other.exe")),
    ] {
        let mut m = metadata("0.4.5");
        m[key] = value;
        assert!(test(&m).is_none(), "{key}");
    }
    assert!(test(&json!({"tag_name":"v1.4.6","assets":[]})).is_none());
    assert!(parse_release(&vec![b' '; MANIFEST_LIMIT as usize + 1]).is_none());
}
#[test]
fn only_the_publishers_https_directory_is_accepted() {
    assert_eq!(
        origin::parse("https://updates.example.org/strata/"),
        Some(Origin {
            host: "updates.example.org",
            port: 443,
            directory: "/strata"
        })
    );
    assert_eq!(
        origin::parse("https://cdn.example.org:8443"),
        Some(Origin {
            host: "cdn.example.org",
            port: 8443,
            directory: ""
        })
    );
    assert_eq!(origin::parse("https://example.org/").unwrap().directory, "");
    for bad in [
        "",
        "http://example.org",
        "https://",
        "https://user@example.org",
        "https://example.org:0",
        "https://example.org:65536",
        "https://example.org:http",
        "https://example.org/#file",
        "https://example.org/../test",
        "https://.example.org/",
        "https://example.org//bad",
        "https://example.org?a=1",
        "https://example.org/%2e",
        "https://example.org/abc\\path",
        "https://bad.example.org/\r\ninfo",
        "https://example.org:443:555/",
    ] {
        assert!(origin::parse(bad).is_none(), "{bad:?}")
    }
}
#[test]
fn only_newer_strata_versions_offer_update() {
    let mut state = State::default();
    let candidate = |v: &str| parse_release(&serde_json::to_vec(&metadata(v)).unwrap()).unwrap();
    for v in [LOCAL, "0.0.0"] {
        state.accept(Ok(candidate(v)));
        assert!(!state.available());
        assert_eq!(state.label(), "检查更新");
        assert_eq!(state.message, "已是最新版本");
    }
    state.accept(Ok(candidate("999999.0.0")));
    assert!(state.available());
    assert_eq!(state.label(), "立即更新");
    state.accept(Ok(candidate(LOCAL)));
    assert!(!state.available());
    state.accept(Ok(candidate("999999.0.0")));
    state.accept(Err("Strata 更新信息无效"));
    assert!(!state.available());
    assert_eq!(state.label(), "检查更新");
}
#[test]
fn no_background_job_or_offer_without_channel() {
    assert_eq!(configured(), channel().is_some());
    if configured() {
        return;
    }
    let mut state = State {
        next: 0,
        ..State::default()
    };
    state.schedule(true);
    assert_eq!(state.next, 0);
    state.start(false);
    state.download(parse_release(&serde_json::to_vec(&metadata("999999.0.0")).unwrap()).unwrap());
    assert!(!state.available() && !state.running() && state.message.is_empty());
}
#[test]
fn about_page_follows_channel() {
    use Action::*;
    unsafe {
        let mut app = crate::tests::test_app();
        app.page = 2;
        app.extra.tab = 2;
        let has = |app: &App, a: Action| app.hits.iter().filter(|(_, b)| *b == a).count() == 1;
        for theme in [1, 2] {
            app.cfg["theme"] = json!(theme);
            app.paint();
            assert!(has(&app, LocalUpdate));
            assert_eq!(has(&app, Updates), configured());
            assert_eq!(has(&app, Check), configured());
            assert!(!has(&app, Recheck));
        }
        if configured() {
            // Deliver a synthetic result through the UI event queue, without a request.
            for (v, offer) in [("999999.0.0", true), (LOCAL, false)] {
                let (tx, _stop) = app.extra.updates.begin(false, "正在检查更新…");
                let r = parse_release(&serde_json::to_vec(&metadata(v)).unwrap()).unwrap();
                tx.send(Event::Check(Ok(r))).unwrap();
                app.pump_updates();
                app.paint();
                assert_eq!(app.extra.updates.available(), offer);
                assert_eq!(has(&app, Recheck), offer);
                assert_eq!(
                    app.extra.updates.label(),
                    if offer {
                        "立即更新"
                    } else {
                        "检查更新"
                    }
                );
            }
        } else {
            // An existing user may have automatic checks enabled in old settings.
            app.cfg["updates"] = json!(true);
            app.extra.updates.next = 0;
            app.pump_updates();
            app.check_action();
            app.recheck();
            assert!(!app.extra.updates.running());
            assert!(!app.extra.updates.available());
            assert_eq!(app.extra.updates.next, 0);
        }
        println!(
            "server_configured={} local_upgrade=true online_controls={} unexpected_job=false",
            configured(),
            configured()
        );
        app.cleanup();
        DestroyWindow(app.h);
    }
}

#[test]
fn staged_release_matches_binary() {
    let (json, path) = if let Some(base) = std::env::var_os("STRATA_TEST_PACKAGE") {
        let base = PathBuf::from(base);
        let json = fs::read(base.join("latest.json")).unwrap();
        let r = parse_release(&json).unwrap();
        (json, base.join(r.file_path()))
    } else {
        let exe = std::env::current_exe().unwrap();
        let bytes = fs::read(&exe).unwrap();
        let mut m = metadata(LOCAL);
        m["size"] = json!(bytes.len());
        m["sha256"] = json!(format!("{:x}", Sha256::digest(&bytes)));
        (serde_json::to_vec(&m).unwrap(), exe)
    };
    let release = parse_release(&json).unwrap();
    let bytes = fs::read(&path).unwrap();
    verify(&bytes, &release.asset).unwrap();
    if option_env!("FW_WINDRES").is_some() {
        assert_eq!(unsafe { upgrade::product(&path) }.unwrap(), release.version);
    }
    assert_eq!(release.version, LOCAL);
    assert!(!release.newer());
    println!(
        "validated Strata v{} size={} sha256={} upgrade_offer=false",
        release.version, release.asset.size, release.asset.digest
    );
}

#[test]
fn validate_binary() {
    let mut bytes = fs::read(std::env::current_exe().unwrap()).unwrap();
    let mut asset = Asset {
        size: bytes.len() as u64,
        digest: format!("{:x}", Sha256::digest(&bytes)),
    };
    verify(&bytes, &asset).unwrap();
    asset.size += 1;
    assert_eq!(verify(&bytes, &asset), Err("文件大小不符"));
    asset.size -= 1;
    let offset = u32::from_le_bytes(bytes[60..64].try_into().unwrap()) as usize;
    let machine = bytes[offset + 4];
    bytes[offset + 4] = 0x4c;
    asset.digest = format!("{:x}", Sha256::digest(&bytes));
    assert_eq!(verify(&bytes, &asset), Err("需要 Windows x64 EXE"));
    bytes[offset + 4] = machine;
    asset.digest = format!("{:x}", Sha256::digest(&bytes));
    bytes[64] ^= 1;
    assert!(verify(&bytes, &asset).is_err());
    bytes[0] = 0;
    asset.digest = format!("{:x}", Sha256::digest(&bytes));
    assert!(verify(&bytes, &asset).is_err())
}
#[test]
#[ignore = "explicit Strata server connectivity check"]
fn release_live() {
    let server = channel().expect("No update directory in this build");
    let release = check(server, &AtomicBool::new(false)).unwrap();
    assert!(version(&release.version).is_some());
}
#[test]
fn check_schedule() {
    let mut next = FIRST;
    for (at, expected) in [
        (0, false),
        (29, false),
        (30, true),
        (31, false),
        (3599, false),
        (3600, true),
        (7200, true),
        (36010, true),
        (36011, false),
    ] {
        assert_eq!(due(at, &mut next), expected)
    }
}

#[test]
fn download_cancelled_before_connect() {
    let cancelled = AtomicBool::new(true);
    assert_eq!(
        unsafe {
            fetch(
                origin::parse("https://example.invalid/").unwrap(),
                "latest.json",
                MAX,
                &cancelled,
                None,
            )
        },
        Err("已取消")
    );
}
#[test]
fn download_bursts_do_not_delay_completion() {
    let (tx, rx) = mpsc::channel();
    let job = Job {
        rx,
        stop: Arc::new(AtomicBool::new(false)),
        auto: false,
    };
    assert!(matches!(job.next_event(), Err(TryRecvError::Empty)));
    for n in 1..=51 {
        tx.send(Event::Progress(n)).unwrap();
    }
    assert!(matches!(job.next_event(), Ok(Event::Progress(51))));
    for n in 52..=100 {
        tx.send(Event::Progress(n)).unwrap();
    }
    tx.send(Event::Ready(Ok(vec![42]))).unwrap();
    drop(tx);
    assert!(matches!(job.next_event(),Ok(Event::Ready(Ok(bytes))) if bytes==[42]));
    assert!(matches!(job.next_event(), Err(TryRecvError::Disconnected)));
}

#[test]
fn download_progress() {
    use std::io::Read;
    let expected = (0..2287104).map(|i| (i % 251) as u8).collect::<Vec<_>>();
    let mut input = expected.as_slice();
    let (tx, rx) = mpsc::channel();
    let bytes = read_stream(
        expected.len() as u64,
        &AtomicBool::new(false),
        Some(&tx),
        |buf| Ok(input.read(&mut buf[..4093]).unwrap()),
    )
    .unwrap();
    assert_eq!(bytes, expected);
    let progress: Vec<_> = rx
        .try_iter()
        .filter_map(|v| match v {
            Event::Progress(n) => Some(n),
            _ => None,
        })
        .collect();
    assert_eq!(progress.last(), Some(&100));
    assert!(progress.windows(2).all(|x| x[0] < x[1]));
}

#[test]
fn download_cancellation_and_bounds() {
    let stop = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel();
    let mut reads = 0;
    let cancelled = read_stream(2048, &stop, Some(&tx), |_| {
        reads += 1;
        if reads == 2 {
            stop.store(true, Ordering::Relaxed);
        }
        Ok(1024)
    });
    assert_eq!(cancelled, Err("已取消"));
    assert!(matches!(rx.try_recv(), Ok(Event::Progress(50))));
    assert!(rx.try_recv().is_err());
    stop.store(false, Ordering::Relaxed);
    assert_eq!(
        read_stream(1024, &stop, None, |_| Ok(1025)),
        Err("下载文件超出声明大小")
    );
    assert_eq!(
        read_stream(MAX, &stop, None, |buf| Ok(buf.len() + 1)),
        Err("下载文件超出声明大小")
    );
    assert_eq!(
        read_stream(MAX, &stop, None, |_| Err("读取下载数据失败")),
        Err("读取下载数据失败")
    );
    drop(rx);
    assert_eq!(
        read_stream(2048, &stop, Some(&tx), |_| Ok(1024)),
        Err("已取消")
    );
}
