//! Shared `build.rs` logic for every winvski app.
//!
//! Each app's `build.rs` is one call:
//!
//! ```ignore
//! fn main() {
//!     winvski_build::embed(winvski_build::Elevation::AdminInRelease);
//! }
//! ```
//!
//! It embeds three Windows resources from the app's own `Cargo.toml` and `resources/app.ico`:
//!
//! - the application manifest (per-monitor DPI awareness, common controls 6, and the requested
//!   execution level),
//! - the icon as resource 1, which is where GPUI loads the window icon from,
//! - a `VERSIONINFO` block carrying `CARGO_PKG_VERSION`, so Explorer and the winvski manager can
//!   read the version of any copy of the exe.

use std::{env, fs, path::PathBuf};

/// Which execution level the manifest asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Elevation {
    /// `requireAdministrator` in release builds, `asInvoker` in debug builds and tests, so day-to-day
    /// development never triggers UAC.
    AdminInRelease,
    /// Always `asInvoker`.
    Never,
}

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3">
    <assemblyIdentity type="win32" name="{{NAME}}" version="{{VERSION4}}" processorArchitecture="*" />
    <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
        <security>
            <requestedPrivileges>
                <requestedExecutionLevel level="{{LEVEL}}" uiAccess="false" />
            </requestedPrivileges>
        </security>
    </trustInfo>
    <asmv3:application>
        <asmv3:windowsSettings>
            <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true</dpiAware>
            <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
        </asmv3:windowsSettings>
    </asmv3:application>
    <dependency>
        <dependentAssembly>
            <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*" />
        </dependentAssembly>
    </dependency>
</assembly>
"#;

/// Embed the manifest, icon and version resource for the crate being built.
pub fn embed(elevation: Elevation) {
    println!("cargo:rerun-if-changed=resources/app.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let name = env::var("CARGO_PKG_NAME").unwrap();
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let description = env::var("CARGO_PKG_DESCRIPTION").unwrap_or_default().replace('"', "'");
    let (a, b, c) = numeric_version(&version);
    let release = env::var("PROFILE").as_deref() == Ok("release");
    let level = match elevation {
        Elevation::AdminInRelease if release => "requireAdministrator",
        _ => "asInvoker",
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let slash = |p: PathBuf| p.display().to_string().replace('\\', "/");

    let manifest_path = out_dir.join("app.manifest.xml");
    let manifest = MANIFEST
        .replace("{{NAME}}", &name)
        .replace("{{VERSION4}}", &format!("{a}.{b}.{c}.0"))
        .replace("{{LEVEL}}", level);
    fs::write(&manifest_path, manifest).unwrap();

    let icon = env::current_dir().unwrap().join("resources/app.ico");
    assert!(icon.exists(), "missing {}; run tools/make_icons.py", icon.display());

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
      VALUE "InternalName", "{name}"
      VALUE "OriginalFilename", "{name}.exe"
      VALUE "ProductName", "{name}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        manifest = slash(manifest_path),
        icon = slash(icon),
    );
    let rc_path = out_dir.join("app.rc");
    fs::write(&rc_path, rc).unwrap();
    embed_resource::compile(&rc_path, embed_resource::NONE).manifest_required().unwrap();
}

/// `0.2.1-beta` → `(0, 2, 1)`.
fn numeric_version(version: &str) -> (u16, u16, u16) {
    let mut parts = version.split(['.', '-', '+']).map(|p| p.parse::<u16>().unwrap_or(0)).chain(std::iter::repeat(0));
    (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap())
}
