// The CLI's binary needs one link argument, on Intel Macs only (EXP-1273
// removed the Swift rpath the linked cua driver used to need).
fn main() {
    // #EXP-2808: x86_64's default deployment target predates Swift in the
    // OS, so the link names Swift's CoreMedia overlay by @rpath, and without
    // one dyld refuses to start the program. The OS keeps it in /usr/lib/swift.
    let target = |key: &str| std::env::var(key).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") == "macos" && target("CARGO_CFG_TARGET_ARCH") == "x86_64" {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,/usr/lib/swift");
    }
}
