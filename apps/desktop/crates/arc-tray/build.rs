//! The icon of `ARC.exe` (Explorer, the taskbar). Nothing on other systems.

fn main() {
    println!("cargo:rerun-if-changed=packaging/arc.rc");
    println!("cargo:rerun-if-changed=packaging/arc.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("packaging/arc.rc", embed_resource::NONE).manifest_optional().expect("embed the app icon");
    }
}
