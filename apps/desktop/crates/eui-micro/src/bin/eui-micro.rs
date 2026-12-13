//! `eui-micro <assets|goldens|vectors|all>`: regenerate the micro target's
//! committed outputs (packages/exponential-ui/micro/, fixtures/micro-display.json).

use eui_micro::gen;

fn main() {
    let what = std::env::args().nth(1).unwrap_or_else(|| "all".into());
    let root = gen::repo_root();
    if matches!(what.as_str(), "assets" | "all") {
        let pack = gen::write_assets(&root);
        eprintln!("assets.bin: {} bytes, id {}", pack.bin.len(), pack.manifest["assetId"]);
    }
    let assets = gen::load(&root);
    if matches!(what.as_str(), "goldens" | "all") {
        gen::write_goldens(&root, assets);
        eprintln!("goldens written");
    }
    if matches!(what.as_str(), "vectors" | "all") {
        gen::write_vectors(&root, assets);
        eprintln!("vectors written");
    }
}
