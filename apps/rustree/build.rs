//! Embeds the app icon and the Windows manifest: per-monitor DPI awareness,
//! plus an admin requirement in release builds so the scanner can read the raw
//! NTFS volume. Debug builds (and `cargo test`) run unelevated and use the
//! folder walk.
//!
//! GPUI loads the window icon from icon resource 1.

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=resources/app.manifest.xml");
    println!("cargo:rerun-if-changed=resources/app.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let level = if env::var("PROFILE").as_deref() == Ok("release") { "requireAdministrator" } else { "asInvoker" };
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    let manifest = out_dir.join("app.manifest.xml");
    let template = fs::read_to_string("resources/app.manifest.xml").unwrap();
    fs::write(&manifest, template.replace("{{LEVEL}}", level)).unwrap();

    let rc = out_dir.join("app.rc");
    let manifest_path = manifest.display().to_string().replace('\\', "/");
    let icon_path = env::current_dir().unwrap().join("resources/app.ico").display().to_string().replace('\\', "/");
    fs::write(&rc, format!("1 24 \"{manifest_path}\"\n1 ICON \"{icon_path}\"\n")).unwrap();
    embed_resource::compile(&rc, embed_resource::NONE).manifest_required().unwrap();
}
