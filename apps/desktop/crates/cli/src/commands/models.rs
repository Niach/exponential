//! `exponential models` (#EXP-2302): this machine's PRIVATE UI generation
//! models (device-models.json PRIVATE UI MODELS). A model is imported on one
//! machine and the owner's other machines pull it peer to peer from Models;
//! nothing here uploads or publishes a model.
//!
//! - `import <file.gguf> --id <id> --name <name> [--version v] [--quant q]`
//! - `import <file.gguf> --id <id> --adapter`: our adapter for it (#AOS-4),
//!   which stays on this machine
//! - `download <id>`: a plain base model from its public pin (#AOS-4)
//! - `list`
//! - `remove <id>`
//! - `generate <request> [--data <json>] [--current <block>]`: one
//!   `generate_ui` call with this computer's Interface model (the same
//!   chain, checks and fallback a run's tool walks).

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{bail, Context as _};
use genui_local::store;

use super::{reject_unknown_flags, take_value, CommandResult};

const USAGE: &str = "\
Usage: exponential models <command>

Commands:
  import <file.gguf> --id <id> --name <name> [--version <v>] [--quant <q>]
                         Import a UI generation model into this machine's models
  import <file.gguf> --id <id> --adapter
                         Import our adapter for a model
  download <id>          Download a base model (qwen3.5-4b, qwen3.5-2b)
  list                   The imported models
  remove <id>            Remove one
  generate <request> [--data <json>] [--current <block>]
                         One generate_ui call with this computer's Interface model
";

pub fn run(args: &[String]) -> CommandResult {
    let Some((cmd, rest)) = args.split_first() else {
        print!("{USAGE}");
        return Ok(ExitCode::from(2));
    };
    let mut rest = rest.to_vec();
    let data_dir = crate::context::data_dir();
    match cmd.as_str() {
        "import" => {
            let id = take_value(&mut rest, "--id").unwrap_or_default();
            let name = take_value(&mut rest, "--name").unwrap_or_default();
            let version = take_value(&mut rest, "--version");
            let quant = take_value(&mut rest, "--quant");
            let adapter = rest.iter().position(|arg| arg == "--adapter").map(|at| rest.remove(at)).is_some();
            reject_unknown_flags(&rest)?;
            let [file] = rest.as_slice() else { bail!("Name one GGUF file.\n\n{USAGE}") };
            if id.is_empty() {
                bail!("Name the model's id (--id), e.g. qwen3.5-4b.");
            }
            if adapter {
                store::import_adapter(&data_dir, &PathBuf::from(file), &id).map_err(anyhow::Error::msg)?;
                println!("Imported the adapter for {id}. It stays on this machine.");
                return Ok(ExitCode::SUCCESS);
            }
            let spec = store::ImportSpec { id, name, version, quant };
            let manifest = store::import(&data_dir, &PathBuf::from(file), &spec, |_| {}).map_err(anyhow::Error::msg)?;
            println!("Imported {} ({}) · {} bytes · sha256 {}", manifest.name, manifest.id, manifest.bytes, manifest.sha256);
            println!("Your other devices can download it in Models while this one is online.");
            Ok(ExitCode::SUCCESS)
        }
        "download" => {
            reject_unknown_flags(&rest)?;
            let [id] = rest.as_slice() else { bail!("Name one base model.\n\n{USAGE}") };
            let Some(base) = genui_local::base::find(id) else { bail!("There is no base model {id}.\n\n{USAGE}") };
            println!("Downloading {}…", base.name);
            base.download(&data_dir).map_err(anyhow::Error::msg)?;
            println!("Installed {} ({}).", base.name, base.id);
            Ok(ExitCode::SUCCESS)
        }
        "list" => {
            reject_unknown_flags(&rest)?;
            let models = store::list(&data_dir);
            if models.is_empty() {
                println!("No UI generation models on this machine.");
            }
            let adapters = genui_local::weights::list(&data_dir);
            for m in models {
                let adapter = adapters.contains(&(m.id.clone(), true)).then_some("with adapter");
                let extra = [m.version.as_deref(), m.quant.as_deref(), adapter].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                println!("{}  {}  {}  {} bytes  sha256 {}", m.id, m.name, extra, m.bytes, m.sha256);
            }
            Ok(ExitCode::SUCCESS)
        }
        "remove" => {
            reject_unknown_flags(&rest)?;
            let [id] = rest.as_slice() else { bail!("Name one model id.\n\n{USAGE}") };
            let manifest = store::remove(&data_dir, id).map_err(anyhow::Error::msg)?;
            println!("Removed {} ({}).", manifest.name, manifest.id);
            Ok(ExitCode::SUCCESS)
        }
        "generate" => {
            let data = take_value(&mut rest, "--data");
            let current = take_value(&mut rest, "--current");
            reject_unknown_flags(&rest)?;
            let request = rest.join(" ");
            let mut arguments = serde_json::json!({ "request": request });
            if let Some(data) = data {
                arguments["data"] = serde_json::from_str(&data).context("--data is not JSON")?;
            }
            if let Some(current) = current {
                arguments["current"] = serde_json::Value::String(current);
            }
            // A hand check fetches the UI runtime now instead of waiting
            // for the next Models report to start it.
            if !store::list(&data_dir).is_empty() && genui_local::runtime::supported() && !genui_local::runtime::is_ready(&data_dir) {
                eprintln!("Downloading llama.cpp {} ({})…", genui_local::runtime::VERSION, genui_local::runtime::BACKEND);
                genui_local::runtime::ensure(&data_dir, |_, _| {}).map_err(anyhow::Error::msg)?;
            }
            let settings = coding::Settings::load(&coding::Settings::default_path(&data_dir));
            let started = std::time::Instant::now();
            let (chain, result) = coding::genui_tool::generate_here(&settings, &data_dir, &arguments);
            let tried: Vec<String> = chain.chain.iter().map(|run| run.label()).collect();
            let skipped: Vec<String> = chain.skipped.iter().map(|skip| format!("{} ({})", skip.label(), skip.reason.id())).collect();
            eprintln!("chain: {} · skipped: {} · {} ms", tried.join(" → "), skipped.join(", "), started.elapsed().as_millis());
            genui_local::server::shutdown();
            match result {
                Ok((block, model)) => {
                    eprintln!("answered by {}", model.label());
                    println!("{block}");
                    Ok(ExitCode::SUCCESS)
                }
                Err(message) => {
                    eprintln!("{message}");
                    Ok(ExitCode::from(1))
                }
            }
        }
        "help" | "--help" | "-h" => {
            print!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        other => {
            eprintln!("Unknown models command `{other}`.\n");
            print!("{USAGE}");
            Ok(ExitCode::from(2))
        }
    }
}
