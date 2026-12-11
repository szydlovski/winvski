fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    // Release builds always run elevated (UAC prompt on launch) so they can kill
    // processes owned by other users and services. Debug builds stay unelevated
    // for easier iteration; the app offers a "restart as admin" button instead.
    let profile = std::env::var("PROFILE").unwrap_or_default();
    let level = if profile == "release" {
        "requireAdministrator"
    } else {
        "asInvoker"
    };

    let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let template = std::fs::read_to_string("resources/app.manifest.xml").unwrap();
    let manifest_path = out_dir.join("app.manifest.xml");
    std::fs::write(&manifest_path, template.replace("{{LEVEL}}", level)).unwrap();

    let manifest = manifest_path.display().to_string().replace('\\', "/");
    let icon = std::path::Path::new("resources/app.ico");
    let mut rc = format!("1 24 \"{manifest}\"\n");
    if icon.exists() {
        let icon = std::fs::canonicalize(icon).unwrap();
        let icon = icon.display().to_string().replace('\\', "/");
        let icon = icon.trim_start_matches("//?/");
        rc.push_str(&format!("IDI_ICON1 ICON \"{icon}\"\n"));
    }
    let rc_path = out_dir.join("app.rc");
    std::fs::write(&rc_path, rc).unwrap();

    println!("cargo:rerun-if-changed=resources/app.manifest.xml");
    println!("cargo:rerun-if-changed=resources/app.ico");
    println!("cargo:rerun-if-changed=build.rs");

    embed_resource::compile(&rc_path, embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
