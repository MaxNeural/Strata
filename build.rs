use std::{env, fs, path::PathBuf, process::Command};
#[path = "src/releases/origin.rs"]
mod origin;
#[path = "src/digits/render.rs"]
mod render;
// Each image is rendered directly from the selected vector, at its native
// pixel size. PNG-backed ICO frames preserve the premultiplied edges.
fn icon(dir: &std::path::Path) -> Vec<u8> {
    use resvg::{tiny_skia, usvg};
    const SIZES: [usize; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];
    let tree = usvg::Tree::from_data(
        include_bytes!("previews/stacked-bubbles.svg"),
        &usvg::Options::default(),
    )
    .unwrap();
    let mut ico = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
    let mut images = Vec::new();
    for n in SIZES {
        let mut pixels = tiny_skia::Pixmap::new(n as _, n as _).unwrap();
        let scale = n as f32 / tree.size().width();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixels.as_mut(),
        );
        assert!(pixels
            .pixels()
            .iter()
            .any(|c| c.alpha() == 255 && c.green() > c.red()));
        let png = pixels.encode_png().unwrap();
        if n == 32 {
            fs::write(dir.join("strata-32.png"), &png).unwrap();
        }
        if n == 256 {
            fs::write(dir.join("strata-256.png"), &png).unwrap();
        }
        ico.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((png.len() as u32).to_le_bytes());
        ico.extend(((6 + 16 * SIZES.len() + images.len()) as u32).to_le_bytes());
        images.extend(png);
    }
    ico.extend(images);
    ico
}
fn main() {
    println!("cargo:rerun-if-changed=previews/stacked-bubbles.svg");
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(dir.join("strata.ico"), icon(&dir)).unwrap();
    for source in [
        "src/digits/glyph.rs",
        "src/digits/render.rs",
        "src/typography.rs",
    ] {
        println!("cargo:rerun-if-changed={source}");
    }
    fs::write(dir.join("strata-digits.bin"), render::atlas()).unwrap();
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Strata.manifest");
    println!("cargo:rerun-if-changed=src/releases/origin.rs");
    println!("cargo:rerun-if-env-changed=STRATA_UPDATE_BASE_URL");
    if let Some(value) = env::var_os("STRATA_UPDATE_BASE_URL") {
        assert!(
            value.is_empty() || value.to_str().and_then(origin::parse).is_some(),
            "STRATA_UPDATE_BASE_URL must be an HTTPS directory without user information, query or fragment"
        );
    }
    println!("cargo:rerun-if-env-changed=FW_WINDRES");
    if env::var("TARGET").is_ok_and(|triple| triple.ends_with("-windows-gnu")) {
        println!("cargo:rustc-link-arg=-Wl,--no-insert-timestamp");
    }
    let windres = env::var_os("FW_WINDRES").map(PathBuf::from).or_else(|| {
        let path = env::var_os("PATH")?;
        env::split_paths(&path)
            .flat_map(|p| {
                [
                    "x86_64-w64-mingw32-windres.exe",
                    "llvm-windres.exe",
                    "windres.exe",
                ]
                .map(|n| p.join(n))
            })
            .find(|v| v.is_file())
    });
    let Some(windres) = windres else {
        println!("cargo:warning=Set FW_WINDRES for the icon, version and DPI manifest");
        return;
    };
    let version = env!("CARGO_PKG_VERSION");
    let manifest = include_str!("Strata.manifest")
        .replace("version=\"1.0.0.0\"", &format!("version=\"{version}.0\""));
    fs::write(dir.join("strata.manifest"), manifest).unwrap();
    let digits = version.replace('.', ",");
    fs::write(
        dir.join("strata.rc"),
        format!(
            r#"1 ICON "strata.ico"
1 24 "strata.manifest"
1 VERSIONINFO
 FILEVERSION {digits},0
 PRODUCTVERSION {digits},0
 FILEOS 0x40004
 FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
 BLOCK "040904B0"
 BEGIN
 VALUE "FileDescription", "Strata\0"
 VALUE "ProductName", "Strata\0"
 VALUE "FileVersion", "{version}\0"
 VALUE "ProductVersion", "{version}\0"
 VALUE "OriginalFilename", "Strata.exe\0"
 END
 END
 BLOCK "VarFileInfo"
 BEGIN
 VALUE "Translation", 0x409, 1200
 END
END
"#
        ),
    )
    .unwrap();
    assert!(Command::new(windres)
        .current_dir(&dir)
        .args(["-i", "strata.rc", "-O", "coff", "-o", "strata.o"])
        .status()
        .unwrap()
        .success());
    println!("cargo:rustc-link-arg={}", dir.join("strata.o").display());
}
