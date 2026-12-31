//! A read-only check of a real app against this computer's Exponential
//! (#ARC-67): lists the apps that have a face, reads one the way the ARC
//! does and runs its save action WITHOUT committing it. Ignored; run it by
//! hand with `APP_REAL_MACHINE_DIR=<data dir> APP_REAL_FACES=<faces dir>
//! cargo test -p backend-arc --test apps_real -- --ignored --nocapture`.

use app_host::face::Inputs;
use app_host::host::{Clock, Io, LocalClock, Running};
use app_host::Face;
use backend_arc::apps::{AppsIo, DeskIo};
use backend_arc::exponential::LocalDesk;

#[test]
#[ignore]
fn a_real_app_reads_and_its_save_runs_without_landing() {
    let (Ok(dir), Ok(faces)) = (std::env::var("APP_REAL_MACHINE_DIR"), std::env::var("APP_REAL_FACES")) else {
        return;
    };
    let io = DeskIo::new(LocalDesk { machine_dir: dir.into() });
    assert!(io.signed_in(), "signed in");
    let me = io.me().expect("an account");
    let faces = Face::all_in(std::path::Path::new(&faces));
    let apps: Vec<_> = io.apps().expect("apps").into_iter().filter(|a| faces.contains_key(&a.package)).collect();
    println!("{} app(s) with a face", apps.len());
    let clock = LocalClock;
    for app in apps {
        let face = faces[&app.package].clone();
        let (mut r, todo) = Running::new(app.clone(), face.clone(), &me, "app", "arc");
        assert_eq!(r.perform(&io, &clock, todo), None);
        let data = r.screen().data();
        println!("{}: {:?}, today {}, left {}", app.name, r.screen().phase(), data["hours"], data["remaining"]);
        // The save's writes, never committed.
        let rows = io.rows(&app, &me, &face.kinds()).expect("rows");
        let envelope = io.envelope(&app).expect("package");
        let today = clock.today();
        let i = Inputs { rows: &rows, me: &me, today: &today, now_ms: clock.now_ms() as f64 };
        let recorded = face.recorded(&i).expect("recorded");
        let args = face.save_args(&i, recorded + 0.25).expect("args");
        let rand = format!("{:064x}", 0);
        match app_host::run::plan(&app.id, &envelope, &rows, &face.save.action, &args, clock.now_ms(), &rand, "arc") {
            Ok(writes) => println!("dry run: {} write(s), not saved", writes.len()),
            Err(e) => panic!("dry run refused: {e:?}"),
        }
    }
}
