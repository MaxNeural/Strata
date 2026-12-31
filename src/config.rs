use super::*;
use std::path::Path;
const START_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const START_NAME: &str = "Strata";

fn command(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::iter::once(34)
        .chain(p.as_os_str().encode_wide())
        .chain("\" --startup\0".encode_utf16())
        .collect()
}
pub fn startup_command() -> Option<Vec<u16>> {
    Some(command(&std::env::current_exe().ok()?))
}
pub(crate) unsafe fn set_startup(enable: bool) -> bool {
    let key = w(START_KEY);
    let name = w(START_NAME);
    if !enable {
        // Do not remove a registration which has moved to another installation.
        if !startup_enabled() {
            return false;
        }
        return matches!(
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()),
            0 | 2
        );
    }
    let Some(path) = startup_command() else {
        return false;
    };
    RegSetKeyValueW(
        HKEY_CURRENT_USER,
        key.as_ptr(),
        name.as_ptr(),
        REG_SZ,
        path.as_ptr() as _,
        (path.len() * 2) as u32,
    ) == 0
}
unsafe fn startup_enabled() -> bool {
    let Some(expected) = startup_command() else {
        return false;
    };
    let mut buf = vec![0u16; expected.len() + 16];
    let mut bytes = (buf.len() * 2) as u32;
    if RegGetValueW(
        HKEY_CURRENT_USER,
        w(START_KEY).as_ptr(),
        w(START_NAME).as_ptr(),
        RRF_RT_REG_SZ,
        null_mut(),
        buf.as_mut_ptr() as _,
        &mut bytes,
    ) != 0
    {
        return false;
    }
    let value =
        String::from_utf16_lossy(&buf[..buf.iter().position(|v| *v == 0).unwrap_or(buf.len())]);
    let exp = String::from_utf16_lossy(&expected[..expected.len() - 1]);
    value.eq_ignore_ascii_case(&exp)
        || value.eq_ignore_ascii_case(exp.trim_end_matches(" --startup"))
}
fn parse(path: &Path) -> Option<Value> {
    let f = fs::File::open(path).ok()?;
    if f.metadata().ok()?.len() > 4 * 1024 * 1024 {
        return None;
    }
    let mut buf = vec![];
    use std::io::Read;
    f.take(4 * 1024 * 1024).read_to_end(&mut buf).ok()?;
    serde_json::from_slice::<Value>(buf.strip_prefix(&[239, 187, 191]).unwrap_or(&buf))
        .ok()
        .filter(Value::is_object)
}
// Only import known data. No executable paths, key reservations, account
// guesses, or startup permissions are taken from a file beside the EXE.
fn convert(old: &Value, rust: bool) -> Value {
    let mut out = json!({});
    if let Some(theme) = old["theme"].as_u64().filter(|v| *v <= 2).or_else(|| {
        match old["theme"].as_str()?.to_ascii_lowercase().as_str() {
            "system" | "auto" => Some(0),
            "light" => Some(1),
            "dark" => Some(2),
            _ => None,
        }
    }) {
        out["theme"] = json!(theme)
    }
    let aliases = if rust {
        &[
            ("compact", "compact"),
            ("badge", "badge"),
            ("guard", "guard"),
            ("hide", "hide"),
            ("updates", "updates"),
        ][..]
    } else {
        &[
            ("collapsed", "compact"),
            ("block_esc", "guard"),
            ("auto_check_update", "updates"),
        ][..]
    };
    for &(src, dst) in aliases {
        if old[src].is_boolean() {
            out[dst] = old[src].clone()
        }
    }
    let bounds = if rust {
        old["bounds"].clone()
    } else {
        let v = &old["window"];
        json!({"x":v["x"],"y":v["y"],"width":v["width"],"height":v["height"],"max":old["maximized"].as_bool().unwrap_or(false)})
    };
    if let Ok(b) = serde_json::from_value::<placement::Bounds>(bounds) {
        if b.width > 0 && b.height > 0 {
            out["bounds"] = json!(b)
        }
    }
    if rust {
        if let Some(notes) = old["notes"].as_object() {
            for (id, n) in notes {
                if !n.is_object() || id.starts_with('~') || id.len() > 160 {
                    continue;
                }
                let mut note = json!({});
                if let Some(name) = n["name"].as_str() {
                    note["name"] = json!(name)
                }
                if let Some(color) = n["color"].as_u64().filter(|v| *v < 6) {
                    note["color"] = json!(color)
                }
                if n["mode"] == 1 {
                    note["mode"] = json!(1)
                }
                if note != json!({}) {
                    out["notes"][id] = note
                }
            }
        }
        if let Some(order) = old["order"].as_array() {
            out["order"] = json!(order
                .iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.starts_with('~') && s.len() < 160)
                .collect::<Vec<_>>())
        }
    }
    out
}
fn load(path: &Path, dir: Option<&Path>) -> Value {
    if path.try_exists().unwrap_or(true) {
        return parse(path).unwrap_or(json!({}));
    }
    if let Some(dir) = dir {
        for (name, rust) in [("FocusWindowRust.json", true), ("FocusWindow.json", false)] {
            if let Some(old) = parse(&dir.join(name)) {
                let result = convert(&old, rust);
                if result != json!({}) {
                    if let Ok(data) = serde_json::to_vec_pretty(&result) {
                        let _ = accounts::atomic(path, &data);
                    }
                    return result;
                }
            }
        }
    }
    json!({})
}
// The previous per-user store belongs to this project. It is kept intact so
// rollback needs only the old exe. Never import startup authorization.
fn migrate(root: &Path, path: &Path) -> Option<Value> {
    if path.try_exists().unwrap_or(true) {
        return None;
    }
    let mut data = parse(&root.join("FocusWindowRust/settings.json"))?;
    data.as_object_mut()?.remove("startup");
    data["auto"] = json!(data["auto"].as_bool().unwrap_or(false));
    accounts::sanitize(&mut data);
    data["schema"] = json!(4);
    if let Ok(bytes) = serde_json::to_vec_pretty(&data) {
        let _ = accounts::atomic(path, &bytes);
    }
    Some(data)
}
pub fn settings() -> (Value, PathBuf) {
    let root = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_else(|| ".".into()));
    let path = root.join("Strata/settings.json");
    let exe = std::env::current_exe().ok();
    let mut cfg =
        migrate(&root, &path).unwrap_or_else(|| load(&path, exe.as_deref().and_then(Path::parent)));
    accounts::sanitize(&mut cfg);
    cfg["startup"] = json!(unsafe { startup_enabled() });
    (cfg, path)
}
#[cfg(all(test, feature = "live-check"))]
#[test]
#[ignore = "read a local settings backup without printing any identifying fields"]
fn existing_settings_compatibility() {
    let path = PathBuf::from(std::env::var_os("STRATA_TEST_SETTINGS").unwrap());
    let previous = parse(&path).expect("valid settings");
    let mut next = load(&path, None);
    accounts::sanitize(&mut next);
    let staged: Value = serde_json::from_slice(&serde_json::to_vec_pretty(&next).unwrap()).unwrap();
    for key in [
        "theme",
        "compact",
        "auto",
        "badge",
        "guard",
        "hide",
        "hotkey",
        "order",
        "notes",
        "updates",
        "combine_tray",
        "bounds",
    ] {
        assert!(
            previous.get(key) == staged.get(key),
            "configuration mismatch in {key}"
        );
    }
    assert!(parse(&path).is_some_and(|v| v == previous));
    println!("settings snapshot compatibility=true account_order=true themes=true notes_and_shortcuts=true source_unchanged=true");
}

#[test]
fn approved_migration() {
    let dir = std::env::temp_dir().join(format!("fw-config-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let old = dir.join("FocusWindow.json");
    let dst = dir.join("app").join("settings.json");
    let data = json!({"theme":"Light","collapsed":true,"block_esc":false,"auto_check_update":false,
        "auto_attach_authorized":true,"startup":true,"toggle_hotkey":77,"paths":["unknown.exe"]});
    let data = serde_json::to_vec(&data).unwrap();
    fs::write(&old, &data).unwrap();
    let result = load(&dst, Some(&dir));
    assert_eq!(
        result,
        json!({"theme":1,"compact":true,"guard":false,"updates":false})
    );
    assert_eq!(fs::read(&old).unwrap(), data);
    fs::write(&dst, b"{}").unwrap();
    assert_eq!(load(&dst, Some(&dir)), json!({}));
    let rust = convert(
        &json!({"notes":{"0-1":{"name":"旧备注超过16个字符一二三四五六七八九十", "path":"no","key":500,"mode":2},"~0":{}}}),
        true,
    );
    assert_eq!(
        rust,
        json!({"notes":{"0-1":{"name":"旧备注超过16个字符一二三四五六七八九十"}}})
    );
    fs::remove_file(dst).unwrap();
    fs::remove_file(old).unwrap();
    fs::remove_dir(dir.join("app")).unwrap();
    fs::remove_dir(dir).unwrap();
}
#[test]
fn quoted_startup() {
    assert_eq!(
        command(Path::new(r"D:\应用 程序\Strata.exe")),
        w("\"D:\\应用 程序\\Strata.exe\" --startup")
    );
}

#[test]
fn strata_config_import_is_one_way() {
    let root = std::env::temp_dir().join(format!("strata-migrate-{}", std::process::id()));
    let src = root.join("FocusWindowRust/settings.json");
    let dst = root.join("Strata/settings.json");
    let prev = json!({"startup":true,"order":["0-x","1-1","2:old","4-1","3-1"],"notes":{"0-x":{"name":"保留","key":1294},"1-1":{"key":500},"2:old":{"name":"deprecated"}},"paths":["a","qq","lark","d","w"],"hotkey":1024});
    accounts::atomic(&src, &serde_json::to_vec(&prev).unwrap()).unwrap();
    let new = migrate(&root, &dst).unwrap();
    assert_eq!(new["order"], json!(["0-x", "4-1", "3-1"]));
    assert_eq!(new["notes"], json!({"0-x":{"name":"保留","key":1294}}));
    assert_eq!(new["paths"], json!(["a", "", "", "d", "w"]));
    assert_eq!(new["hotkey"], 1024);
    assert!(new.get("startup").is_none());
    assert!(migrate(&root, &dst).is_none());
    assert_eq!(parse(&src).unwrap(), prev);
    assert_eq!(parse(&dst).unwrap(), new);
    fs::remove_file(&src).unwrap();
    fs::remove_file(&dst).unwrap();
    fs::remove_dir(src.parent().unwrap()).unwrap();
    fs::remove_dir(dst.parent().unwrap()).unwrap();
    fs::remove_dir(root).unwrap();
}
