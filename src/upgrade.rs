use super::*;
use releases::{Asset, Result, MAX};
use sha2::{Digest, Sha256};
use std::{io::Write, os::windows::ffi::OsStrExt, path::Path};
use windows_sys::Win32::Storage::FileSystem::*;
fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}
pub unsafe fn product(path: &Path) -> Result<String> {
    let wide = wide(path);
    let len = GetFileVersionInfoSizeW(wide.as_ptr(), null_mut());
    if len == 0 || len > 1_048_576 {
        return Err("升级包缺少版本信息");
    }
    let mut data = vec![0u8; len as usize];
    if GetFileVersionInfoW(wide.as_ptr(), 0, len, data.as_mut_ptr() as _) == 0 {
        return Err("读取版本失败");
    }
    let field = |key: &str| -> Result<String> {
        let mut p = null_mut();
        let mut n = 0;
        if VerQueryValueW(
            data.as_ptr() as _,
            w(&format!(r"\StringFileInfo\040904B0\{key}")).as_ptr(),
            &mut p,
            &mut n,
        ) == 0
            || p.is_null()
            || !(1..=128).contains(&n)
            || p as usize % 2 != 0
            || (p as usize) < data.as_ptr() as usize
            || (p as usize).saturating_add(n as usize * 2) > data.as_ptr() as usize + data.len()
        {
            return Err("版本资源不兼容");
        }
        Ok(
            String::from_utf16_lossy(std::slice::from_raw_parts(p as *const u16, n as usize))
                .trim_end_matches('\0')
                .to_owned(),
        )
    };
    if field("ProductName")? != "Strata" || field("OriginalFilename")? != "Strata.exe" {
        return Err("仅支持 Strata 升级包");
    }
    let ver = field("FileVersion")?;
    if field("ProductVersion")? != ver {
        return Err("升级包版本信息不一致");
    }
    releases::version(&ver).ok_or("无法确认产品版本")?;
    Ok(ver)
}
pub fn read_package(path: &Path) -> Result<Vec<u8>> {
    let entry = fs::metadata(path).map_err(|_| "无法读取所选文件")?;
    if !entry.is_file() || !(65536..=MAX).contains(&entry.len()) {
        return Err("升级文件大小异常");
    }
    let sum = path.with_extension("exe.sha256");
    if !fs::metadata(&sum).is_ok_and(|m| m.is_file() && m.len() <= 1024) {
        return Err("缺少同目录 .exe.sha256 校验文件");
    }
    let text = fs::read_to_string(sum).map_err(|_| "校验文件读取失败")?;
    let digest = releases::sha(
        text.trim_start_matches('\u{feff}')
            .split_whitespace()
            .next()
            .unwrap_or(""),
    )
    .ok_or("摘要格式错误")?;
    let bytes = fs::read(path).map_err(|_| "无法读取升级包")?;
    releases::verify(
        &bytes,
        &Asset {
            digest,
            size: entry.len(),
        },
    )?;
    Ok(bytes)
}
unsafe fn rename(from: &Path, to: &Path) -> bool {
    MoveFileExW(
        wide(from).as_ptr(),
        wide(to).as_ptr(),
        MOVEFILE_WRITE_THROUGH,
    ) != 0
}
struct Stage {
    path: PathBuf,
}
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}
impl Stage {
    fn write(exe: &Path, bytes: &[u8]) -> Result<Self> {
        let path = exe.with_extension(format!("fw-{}.stage.exe", std::process::id()));
        let mut file = fs::File::create_new(&path).map_err(|_| "程序目录不可写或暂存文件已存在")?;
        let stage = Self { path };
        if file.write_all(bytes).and_then(|_| file.sync_all()).is_err() {
            drop(file);
            return Err("升级包写入失败");
        }
        drop(file);
        Ok(stage)
    }
}
pub unsafe fn swap(
    exe: &Path,
    stage: &Path,
    backup: &Path,
    launch: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if backup.exists() || !rename(exe, backup) {
        return Err("保留旧版本失败，请检查目录权限");
    }
    if !rename(stage, exe) {
        return if rename(backup, exe) {
            Err("替换失败，旧版已恢复")
        } else {
            Err("替换失败，请从同目录 .old 恢复")
        };
    }
    if let Err(reason) = launch() {
        if !rename(exe, stage) || !rename(backup, exe) {
            return Err("自动回退失败，请从同目录 .old 恢复");
        }
        return Err(reason);
    }
    Ok(())
}
impl App {
    pub unsafe fn local_update(&mut self) {
        if self.extra.updates.running() {
            self.status = "请先完成或取消当前下载".into();
            return;
        }
        let mut buf = [0u16; 2048];
        let filter = w("Strata 升级包\0*.exe\0");
        let title = w("选择受信任的 Strata EXE，旁边须有 .exe.sha256");
        let mut of: OPENFILENAMEW = zeroed();
        of.lStructSize = size_of::<OPENFILENAMEW>() as _;
        of.hwndOwner = self.h;
        of.lpstrFilter = filter.as_ptr();
        of.lpstrFile = buf.as_mut_ptr();
        of.lpstrTitle = title.as_ptr();
        of.nMaxFile = buf.len() as _;
        of.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR;
        if GetOpenFileNameW(&mut of) == 0 {
            return;
        }
        let path = PathBuf::from(String::from_utf16_lossy(
            &buf[..buf.iter().position(|v| *v == 0).unwrap_or(0)],
        ));
        match read_package(&path) {
            Ok(bytes) => self.install_package(&bytes, None),
            Err(e) => self.status = e.into(),
        }
    }
    pub unsafe fn install_package(&mut self, bytes: &[u8], tag: Option<&str>) {
        if let Err(e) = self.install(bytes, tag) {
            self.status = e.into();
            self.extra.updates.message = e.into();
            self.refresh()
        }
    }
    unsafe fn install(&mut self, bytes: &[u8], tag: Option<&str>) -> Result<()> {
        let exe = std::env::current_exe().map_err(|_| "找不到当前程序")?;
        let stage = Stage::write(&exe, bytes)?;
        let version = product(&stage.path)?;
        if releases::version(&version) <= releases::version(releases::LOCAL) {
            return Err("请选择更高版本的 Strata");
        }
        if tag.is_some_and(|t| releases::version(t) != releases::version(&version)) {
            return Err("版本号与发布记录不匹配");
        }
        let hash = format!("{:x}", Sha256::digest(bytes));
        let msg=format!("更新 Strata 至 {version}？\n\n将恢复已接入窗口，替换本程序并重启。请确认升级包来源可信。\n\nSHA-256\n{hash}");
        if MessageBoxW(
            self.h,
            w(&msg).as_ptr(),
            w("确认升级").as_ptr(),
            MB_OKCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) != IDOK
        {
            return Ok(());
        }
        if !fs::read(&stage.path).is_ok_and(|b| b == bytes) {
            return Err("升级文件已变化，已取消");
        }
        let state = restart::Session::capture(self, &exe)?;
        self.remember();
        if !self.persist() {
            return Err("无法保存配置，已取消更新");
        }
        if !self.restore_all() {
            return Err("部分窗口无法弹出，已取消更新");
        }
        if let Err(e) = swap(&exe, &stage.path, &state.backup(&exe), || {
            state.launch(&exe)
        }) {
            state.recover(self);
            return Err(e);
        }
        refresh_checksum(&exe, &state.hash, &hash);
        self.notify(NIM_DELETE);
        self.release_key("");
        DestroyWindow(self.h);
        Ok(())
    }
}

#[cfg(all(test, feature = "live-check"))]
#[test]
#[ignore = "use verified previous and candidate copies inside a new scratch directory"]
fn local_package_rollback() {
    use sha2::{Digest, Sha256};
    let old_path = PathBuf::from(std::env::var_os("STRATA_PREVIOUS_EXE").unwrap());
    let new_path = PathBuf::from(std::env::var_os("STRATA_NEXT_EXE").unwrap());
    let original = read_package(&old_path).unwrap();
    let candidate = read_package(&new_path).unwrap();
    let old_hash = format!("{:x}", Sha256::digest(&original));
    let new_hash = format!("{:x}", Sha256::digest(&candidate));
    assert_eq!(old_hash, std::env::var("STRATA_PREVIOUS_SHA").unwrap());
    assert_eq!(new_hash, std::env::var("STRATA_NEXT_SHA").unwrap());
    let root = std::env::temp_dir().join(format!("strata-package-test-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let exe = root.join("Strata.exe");
    let sum = root.join("Strata.exe.sha256");
    let previous = root.join("Strata.old");
    fs::write(&exe, &original).unwrap();
    fs::write(&sum, format!("{old_hash}  Strata.exe")).unwrap();
    let stage = Stage::write(&exe, &candidate).unwrap();
    unsafe {
        let previous_version = product(&exe).unwrap();
        assert_ne!(previous_version, releases::LOCAL);
        assert_eq!(product(&stage.path).unwrap(), releases::LOCAL);
        assert_eq!(
            swap(&exe, &stage.path, &previous, || Err("synthetic failure")),
            Err("synthetic failure")
        );
        assert!(read_package(&exe).unwrap() == original && !previous.exists());
        swap(&exe, &stage.path, &previous, || {
            let s = std::process::Command::new(&exe)
                .arg("--self-test")
                .status()
                .map_err(|_| "cannot start")?;
            s.success().then_some(()).ok_or("self-test failed")
        })
        .unwrap();
        refresh_checksum(&exe, &old_hash, &new_hash);
        assert!(
            read_package(&exe).unwrap() == candidate && fs::read(&previous).unwrap() == original
        );
        assert_eq!(product(&exe).unwrap(), releases::LOCAL);
        let selected = root.join("candidate.old");
        swap(&exe, &previous, &selected, || Ok(())).unwrap();
        refresh_checksum(&exe, &new_hash, &old_hash);
        assert!(read_package(&exe).unwrap() == original);
        assert_eq!(product(&exe).unwrap(), previous_version);
        fs::remove_file(&selected).unwrap();
    }
    drop(stage);
    fs::remove_file(exe).unwrap();
    fs::remove_file(sum).unwrap();
    fs::remove_dir(root).unwrap();
    println!("staged verified binaries old={old_hash} candidate={new_hash} failure_restored=true installed_self_test=true old_checksum_restored=true");
}

#[test]
fn stage_and_rollback() {
    unsafe {
        let root = std::env::temp_dir().join(format!("fw-rollback-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let exe = root.join("Strata.exe");
        let old = root.join("Strata.old");
        fs::write(&exe, b"old").unwrap();
        let stage = Stage::write(&exe, b"new").unwrap();
        assert!(swap(&exe, &stage.path, &old, || Err("simulated failure")).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"old");
        assert!(!old.exists());
        assert_eq!(fs::read(&stage.path).unwrap(), b"new");
        fs::write(&old, b"third-party").unwrap();
        assert!(swap(&exe, &stage.path, &old, || Ok(())).is_err());
        assert_eq!(fs::read(&old).unwrap(), b"third-party");
        fs::remove_file(&old).unwrap();
        swap(&exe, &stage.path, &old, || Ok(())).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert_eq!(fs::read(&old).unwrap(), b"old");
        drop(stage);
        fs::remove_file(&exe).unwrap();
        fs::remove_file(&old).unwrap();
        fs::remove_dir(&root).unwrap();
    }
}
#[test]
fn own_resource() {
    if option_env!("FW_WINDRES").is_some() {
        unsafe {
            assert_eq!(
                product(&std::env::current_exe().unwrap()).unwrap(),
                releases::LOCAL
            )
        }
    }
}

// Leave unrelated user-authored checksum files alone. Only update a sidecar
// which still matches the executable that just completed the handoff.
fn refresh_checksum(exe: &Path, previous: &str, next: &str) {
    let sum = exe.with_extension("exe.sha256");
    let Some(filename) = exe.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    if !fs::symlink_metadata(&sum).is_ok_and(|m| m.is_file() && m.len() <= 1024) {
        return;
    }
    let Ok(line) = fs::read_to_string(&sum) else {
        return;
    };
    if !line
        .trim()
        .eq_ignore_ascii_case(&format!("{previous}  {filename}"))
    {
        return;
    }
    let _ = accounts::atomic(&sum, format!("{next}  {filename}\r\n").as_bytes());
}
#[test]
fn sidecar_after_update() {
    let dir = std::env::temp_dir().join(format!("fw-checksum-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let exe = dir.join("Strata.exe");
    let sum = exe.with_extension("exe.sha256");
    let before = "a".repeat(64);
    let after = "b".repeat(64);
    fs::write(&sum, format!("{before}  Strata.exe\n")).unwrap();
    refresh_checksum(&exe, &before, &after);
    assert_eq!(
        fs::read_to_string(&sum).unwrap().trim(),
        format!("{after}  Strata.exe")
    );
    fs::write(&sum, "custom").unwrap();
    refresh_checksum(&exe, &before, &after);
    assert_eq!(fs::read_to_string(&sum).unwrap(), "custom");
    fs::remove_file(sum).unwrap();
    fs::remove_dir(dir).unwrap()
}
