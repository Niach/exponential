//! `exponential-screen-permission withdraw|restore`, run by pkexec only
//! (#EDE-327; see the library).

fn main() {
    // Safety: no preconditions.
    unsafe { libc::umask(0o022) };
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    // Safety: no preconditions.
    let ids = unsafe { (libc::getuid(), libc::geteuid()) };
    let pkexec_uid = std::env::var_os("PKEXEC_UID");
    let dir = std::path::Path::new(ede_screen_permission::DIR);
    match ede_screen_permission::run(&args, ids, pkexec_uid.as_deref(), dir, 0, ede_screen_permission::user_exists) {
        Ok((uid, verb)) => {
            let (app, permission) = ede_screen_permission::subject(&args).expect("checked by run");
            if let Err(e) = ede_screen_permission::grants(std::path::Path::new(ede_grants::STORE_DIR), 0, uid, verb, app.as_ref(), permission) {
                eprintln!("exponential-screen-permission: the grants store: {e}");
                std::process::exit(1);
            }
            // The person's compositor reads their answers again.
            if let Err(e) = ede_screen_permission::mark_changed(dir, 0, uid) {
                eprintln!("exponential-screen-permission: telling the compositor: {e}");
            }
            eprintln!("exponential-screen-permission: {verb:?} for user {uid}");
        }
        Err(e) => {
            eprintln!("exponential-screen-permission: {e}");
            std::process::exit(1);
        }
    }
}
