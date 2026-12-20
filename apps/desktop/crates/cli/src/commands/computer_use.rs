//! `exponential computer-use on|off|status` — this machine's Computer use
//! switch (`settings.json` `computerUse`).

use std::process::ExitCode;

use super::CommandResult;
use crate::context;

const USAGE: &str = "usage: exponential computer-use on|off|status";

pub fn run(args: &[String]) -> CommandResult {
    let [verb] = args else { anyhow::bail!(USAGE) };
    let path = coding::Settings::default_path(&context::data_dir());
    let mut settings = coding::Settings::load(&path);
    let on = match verb.as_str() {
        "on" => true,
        "off" => false,
        "status" => settings.computer_use,
        _ => anyhow::bail!(USAGE),
    };
    if settings.computer_use != on {
        settings.computer_use = on;
        settings.save(&path)?;
    }
    println!("Computer use is {}.", if on { "on" } else { "off" });
    Ok(ExitCode::SUCCESS)
}
