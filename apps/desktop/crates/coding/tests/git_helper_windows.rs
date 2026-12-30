//! #EXP-2932: on Windows, after `install_git_helper`, git finds
//! `git-remote-exp` wherever the app and the daemon start it: their own git,
//! a child that inherits their environment, and a session or terminal on
//! `login_path`; also after a re-read of the registry's PATH. The git is
//! Git for Windows as a person has it: only its `cmd` on PATH. Clone, fetch
//! and push through the same script: git-remote-exp's `tests/roundtrip.rs`.

#[cfg(not(windows))]
fn main() {
    println!("skipped: Windows only");
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    if git_remote_exp::invoked_as_helper() {
        api::http::init();
        return git_remote_exp::main_with(coding::ecode_helper::helper_auth);
    }
    windows::all();
    std::process::ExitCode::SUCCESS
}

#[cfg(windows)]
mod windows {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::path::Path;
    use std::process::Command;

    const SHA: &str = "1111111111111111111111111111111111111111";

    /// The server's `refs`, for every request.
    fn server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                    line.clear();
                }
                let body = format!(r#"{{"head":"refs/heads/main","refs":{{"refs/heads/main":"{SHA}"}}}}"#);
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        url
    }

    fn finds_the_helper(what: &str, mut git: Command, dir: &Path) {
        let out = git.args(["ls-remote", "exp://team/app"]).current_dir(dir).output().unwrap();
        let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && stdout.contains(SHA), "{what}: {:?}\n{stdout}{stderr}", out.status);
        println!("ok: {what}");
    }

    fn every_git(when: &str, dir: &Path) {
        finds_the_helper(&format!("{when}: the app's own git"), eagent::git_command::Git::new().command().unwrap(), dir);
        finds_the_helper(&format!("{when}: a child"), Command::new("git"), dir);
        let mut session = Command::new("git");
        session.env("PATH", eagent::spawn::login_path());
        finds_the_helper(&format!("{when}: a session's git"), session, dir);
    }

    pub fn all() {
        let root = std::env::temp_dir().join(format!("exp git helper {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bin = root.join("data").join("bin");
        std::fs::create_dir_all(&root).unwrap();
        // Off PATH: a build machine's other Git and MSYS dirs (with `sh`),
        // and cargo's output dir, which can hold a built git-remote-exp.exe.
        let path: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .filter(|entry| !entry.join("git-remote-exp.exe").exists())
            .filter(|entry| {
                let entry = entry.to_string_lossy().to_lowercase();
                entry.trim_end_matches('\\').ends_with(r"git\cmd")
                    || !["\\git\\", "msys", "mingw"].iter().any(|part| entry.contains(part))
            })
            .collect();
        std::env::set_var("PATH", std::env::join_paths(path).unwrap());
        std::env::set_var("EXP_GIT_SERVER", server());
        std::env::set_var("EXP_GIT_TOKEN", "expg_test");

        let before = Command::new("git").args(["ls-remote", "exp://team/app"]).current_dir(&root).output().unwrap();
        assert!(!before.status.success(), "no helper yet");

        coding::ecode_helper::install_git_helper(&root.join("data"));
        assert_eq!(std::fs::read_dir(&bin).unwrap().count(), 1);
        every_git("installed", &root);

        // The next start, and a re-check of the tools (#EXP-419).
        coding::ecode_helper::install_git_helper(&root.join("data"));
        let on_path = std::env::split_paths(&std::env::var_os("PATH").unwrap()).filter(|dir| *dir == bin).count();
        assert_eq!(on_path, 1);
        eagent::process::refresh_windows_path();
        every_git("PATH re-read", &root);

        // Another program's older script goes at the next start.
        std::fs::write(bin.join("git-remote-exp"), "#!/bin/sh\nexit 9\n").unwrap();
        coding::ecode_helper::install_git_helper(&root.join("data"));
        every_git("installed over another", &root);
        let _ = std::fs::remove_dir_all(&root);
    }
}
