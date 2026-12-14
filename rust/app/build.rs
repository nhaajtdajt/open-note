//! Gives the programs their icon, manifest and version, through msys2's windres.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets it"));
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/OpenNote");
    let (icon, manifest) = (assets.join("Assets/app.ico"), Path::new(env!("CARGO_MANIFEST_DIR")).join("app.manifest"));
    let version = env!("CARGO_PKG_VERSION");
    let numbers = format!("{},0", version.replace('.', ","));
    let name = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let rc = format!(
        r#"1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "Open Note Lab"
      VALUE "ProductName", "Open Note Lab"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = name(&icon),
        manifest = name(&manifest),
    );
    let (script, object) = (out.join("app.rc"), out.join("app.o"));
    std::fs::write(&script, rc).expect("app.rc");
    let windres = std::env::var("WINDRES").unwrap_or_else(|_| "windres".into());
    let done = Command::new(&windres).arg("--codepage=65001").arg(&script).arg(&object).status();
    assert!(done.is_ok_and(|s| s.success()), "windres is needed: put C:/msys64/ucrt64/bin on PATH");
    println!("cargo:rustc-link-arg-bins={}", object.display());
    for file in [&icon, &manifest] {
        println!("cargo:rerun-if-changed={}", file.display());
    }
    println!("cargo:rerun-if-changed=build.rs");
}
