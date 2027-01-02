//! Writes the store's folder from a folder of packages (#AOS-5), for
//! `.github/actions/updater-feed` to sign:
//! `cargo run -p app-host --example store -- <packages> <empty folder>`

use std::path::Path;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to] = &args[..] else { return Err("usage: store <packages> <empty folder>".into()) };
    for package in app_host::store::build(Path::new(from), Path::new(to))? {
        println!("{} {}", package.id, package.version);
    }
    Ok(())
}
