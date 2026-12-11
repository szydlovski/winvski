//! Embeds the Windows manifest (always `asInvoker`: the manager never runs elevated), the app icon
//! and a VERSIONINFO resource carrying `CARGO_PKG_VERSION`, so the manager can read its own version
//! from any copy of itself the same way it reads the version of a tool it adopts.
//!
//! GPUI loads the window icon from icon resource 1.

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=resources/app.manifest.xml");
    println!("cargo:rerun-if-changed=resources/app.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let here = env::current_dir().unwrap();
    let slash = |p: PathBuf| p.display().to_string().replace('\\', "/");
    let manifest = slash(here.join("resources/app.manifest.xml"));
    let icon = slash(here.join("resources/app.ico"));

    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let mut nums = version
        .split(['.', '-', '+'])
        .map(|p| p.parse::<u16>().unwrap_or(0))
        .chain(std::iter::repeat(0));
    let (a, b, c) = (nums.next().unwrap(), nums.next().unwrap(), nums.next().unwrap());
    let description = env::var("CARGO_PKG_DESCRIPTION").unwrap_or_default().replace('"', "'");

    let rc = format!(
        r#"1 24 "{manifest}"
1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "winvski"
      VALUE "FileDescription", "{description}"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "winvski"
      VALUE "OriginalFilename", "winvski.exe"
      VALUE "ProductName", "winvski"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let rc_path = out_dir.join("app.rc");
    fs::write(&rc_path, rc).unwrap();
    embed_resource::compile(&rc_path, embed_resource::NONE).manifest_required().unwrap();
}
