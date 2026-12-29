#[path = "../../../packaging/plugin_files.rs"]
mod plugin_files;

fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    println!(
        "cargo:rerun-if-changed={}",
        root.join("assets/plugins").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        root.join("config/yezi.toml").display()
    );
    plugin_files::read(&root).expect("invalid offline plugin distribution");
    tauri_build::build()
}
