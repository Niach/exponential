//! `eengine-gates`: the whole-app gates as a CLI (#VAPP-319), for the
//! #GEN-6 dataset pipeline, which calls it as a subprocess.
//!
//! ```text
//! eengine-gates --version
//! eengine-gates check <app.express | package.json> [--profile host.json] [--spec spec.json]
//!     [--fixtures fixtures.json] [--runs N] [--walks N] [--walk-len N] [--exhaustive-cap N]
//!     [--seed N] [--z3] [--emit-screens] [--allow-no-tests]
//! ```
//!
//! Prints the report as one JSON object on stdout. Exit 0 = no gate failed,
//! 1 = rejected (a hard negative), 2 = usage or input error.

use std::process::ExitCode;

use eengine_gates::{check_app, AppSpec, HostProfile, Options, Recorded, Source};
use serde_json::Value as Json;

fn read_json(path: &str) -> Result<Json, String> {
    let s = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    serde_json::from_str(&s).map_err(|e| format!("{path}: {e}"))
}

fn usage() -> ExitCode {
    eprintln!("usage: eengine-gates check <app.express|package.json> [--profile F] [--spec F] [--fixtures F] [--runs N] [--walks N] [--walk-len N] [--exhaustive-cap N] [--seed N] [--z3] [--emit-screens] [--allow-no-tests]\n       eengine-gates --version");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version" | "-V") => {
            println!("eengine-gates {} (engine {})", eengine_gates::VERSION, eengine_core::ENGINE);
            return ExitCode::SUCCESS;
        }
        Some("check") => {}
        _ => return usage(),
    }
    match run(&args[1..]) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("eengine-gates: {e}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    let mut file = None;
    let mut profile = HostProfile::builtin();
    let mut spec = None;
    let mut fixtures = Vec::new();
    let mut nums: Vec<(&str, u64)> = Vec::new();
    let mut flags = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let next = args.get(i + 1).cloned().ok_or(format!("{a} needs a value"));
        let val = || -> Result<String, String> { next.clone() };
        let takes = matches!(a, "--profile" | "--spec" | "--fixtures" | "--runs" | "--walks" | "--walk-len" | "--exhaustive-cap" | "--seed");
        match a {
            "--profile" => profile = HostProfile::from_json(&read_json(&val()?)?)?,
            "--spec" => spec = Some(AppSpec::from_json(&read_json(&val()?)?)?),
            "--fixtures" => fixtures = Recorded::list_from_json(&read_json(&val()?)?)?,
            "--runs" | "--walks" | "--walk-len" | "--exhaustive-cap" | "--seed" => {
                let v = val()?;
                nums.push((a, v.parse().map_err(|_| format!("{a}: a number"))?));
            }
            "--z3" | "--emit-screens" | "--allow-no-tests" => flags.push(a),
            f if f.starts_with("--") => return Err(format!("unknown flag {f}")),
            f => {
                if file.replace(f.to_string()).is_some() {
                    return Err("one app per call".into());
                }
            }
        }
        i += if takes { 2 } else { 1 };
    }
    let file = file.ok_or("no app file")?;
    let source = if file.ends_with(".express") {
        Source::Express(std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?)
    } else {
        Source::Package(read_json(&file)?)
    };
    let mut opts = Options::new(profile);
    opts.spec = spec;
    opts.fixtures = fixtures;
    for (k, v) in nums {
        match k {
            "--runs" => opts.runs = v as u32,
            "--walks" => opts.walks = v as u32,
            "--walk-len" => opts.walk_len = v as u32,
            "--exhaustive-cap" => opts.exhaustive_cap = v as u32,
            _ => opts.seed = Some(v),
        }
    }
    opts.z3 = flags.contains(&"--z3");
    opts.emit_screens = flags.contains(&"--emit-screens");
    opts.allow_no_tests = flags.contains(&"--allow-no-tests");
    let report = check_app(&source, &opts, None);
    println!("{}", report.to_json());
    Ok(if report.rejected() { ExitCode::from(1) } else { ExitCode::SUCCESS })
}
