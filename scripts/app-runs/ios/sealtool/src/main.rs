// stdin = one JSON job, stdout = its answer. Test rig only.
use enet_core::{sealed, sealed_file, sealed_message as m};
use serde_json::{json, Value};
fn main() {
    let job: Value = serde_json::from_reader(std::io::stdin()).unwrap();
    let s = |f: &str| job[f].as_str().unwrap().to_string();
    let public = || -> [u8; 32] { sealed::b64url_decode(&s("public")).unwrap().try_into().unwrap() };
    let out = match job["op"].as_str().unwrap() {
        "key" => { let k = sealed::generate_tree_key(); json!({"public": k.public_key(), "secret": sealed::b64url_encode(&k.secret)}) }
        "file" => { let e = sealed_file::seal_file(s("source").as_ref(), s("target").as_ref()).unwrap(); json!({"fileId": e.file_id, "key": e.key, "size": e.size}) }
        "message" => { let files = m::read_sealed_files(&job["files"]).expect("files"); json!(m::seal_message(&public(), 1, &s("rootId"), &s("sender"), &s("text"), &files).unwrap()) }
        "card" => { let files = m::read_sealed_files(&job["files"]).expect("files"); m::seal_file_card(&public(), 1, &s("rootId"), &job["card"], &files, &[]).unwrap() }
        _ => panic!("op"),
    };
    println!("{out}");
}
