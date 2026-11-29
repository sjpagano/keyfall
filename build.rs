// Puts the app icon (and version info) into the Windows .exe so Explorer and the taskbar show it.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico = std::path::Path::new("assets/icon.ico").canonicalize().unwrap();
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap();
    let nums: Vec<u32> = ver.split('.').map(|x| x.parse().unwrap_or(0)).chain([0, 0, 0, 0]).take(4).collect();
    let rc = out.join("app.rc");
    let name = "Keyfall";
    std::fs::write(
        &rc,
        format!(
            r#"1 ICON "{ico}"
1 VERSIONINFO
FILEVERSION {a},{b},{c},{d}
PRODUCTVERSION {a},{b},{c},{d}
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "{name} piano visualizer"
      VALUE "ProductName", "{name}"
      VALUE "FileVersion", "{ver}"
      VALUE "ProductVersion", "{ver}"
      VALUE "OriginalFilename", "{name}.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
            ico = ico.display().to_string().replace('\\', "/"),
            a = nums[0],
            b = nums[1],
            c = nums[2],
            d = nums[3],
        ),
    )
    .unwrap();
    let windres = if cfg!(windows) { "windres".to_string() } else { "x86_64-w64-mingw32-windres".to_string() };
    let obj = out.join("app-res.o");
    let ok = std::process::Command::new(&windres).arg(&rc).arg("-O").arg("coff").arg("-o").arg(&obj).status().map(|s| s.success()).unwrap_or(false);
    if ok {
        println!("cargo:rustc-link-arg-bins={}", obj.display());
    } else {
        println!("cargo:warning=windres not found; the .exe will have no icon");
    }
}
