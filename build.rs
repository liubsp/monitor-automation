fn main() {
    const RESOURCE: &str = "assets/windows/monitor-automation.rc";
    const MANIFEST: &str = "assets/windows/monitor-automation.manifest";

    println!("cargo:rerun-if-changed={RESOURCE}");
    println!("cargo:rerun-if-changed={MANIFEST}");
    println!("cargo:rerun-if-changed=assets/windows/tray-light-taskbar.ico");
    println!("cargo:rerun-if-changed=assets/windows/tray-dark-taskbar.ico");
    let part = |key: &str| std::env::var(key).expect("Cargo sets the package version");
    let version_number = format!(
        "VERSION_NUMBER={},{},{},0",
        part("CARGO_PKG_VERSION_MAJOR"),
        part("CARGO_PKG_VERSION_MINOR"),
        part("CARGO_PKG_VERSION_PATCH")
    );
    let version_text = format!("VERSION_TEXT={}", part("CARGO_PKG_VERSION"));
    embed_resource::compile_for(
        RESOURCE,
        ["monitor-automation-tray"],
        [version_number, version_text],
    )
    .manifest_required()
    .expect("failed to compile tray resources");
}
