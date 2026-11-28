fn main() {
    const RESOURCE: &str = "assets/windows/monitor-automation.rc";
    const MANIFEST: &str = "assets/windows/monitor-automation.manifest";

    println!("cargo:rerun-if-changed={RESOURCE}");
    println!("cargo:rerun-if-changed={MANIFEST}");
    embed_resource::compile_for(RESOURCE, ["monitor-automation-tray"], embed_resource::NONE)
        .manifest_required()
        .expect("failed to compile tray resources");
}
