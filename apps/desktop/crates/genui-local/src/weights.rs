//! #AOS-4: a job's local model on disk and one completion of it: the plain
//! model (`models/ui/<id>/model.gguf`), and with our adapter the same file
//! plus `adapter.gguf` beside it, applied by `llama-server` at run time
//! (`--lora`). Everything that depends on HOW the two are loaded is here.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::local::{completion, Pass};
use crate::{runtime, server, store};

/// Our adapter's file beside its model.
pub const ADAPTER_FILE: &str = "adapter.gguf";

/// What a server is started with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Weights {
    pub model: PathBuf,
    pub adapter: Option<PathBuf>,
}

impl Weights {
    /// The model alone.
    pub fn plain(model: PathBuf) -> Weights {
        Weights { model, adapter: None }
    }

    /// `id`'s files here; `Err` = why not.
    pub fn of(data_dir: &Path, id: &str, adapter: bool) -> Result<Weights, String> {
        if store::installed(data_dir, id).is_none() {
            return Err(format!("{id} is not downloaded"));
        }
        let mut out = Weights::plain(store::model_file(data_dir, id)?);
        if adapter {
            let file = out.model.with_file_name(ADAPTER_FILE);
            if !file.is_file() {
                return Err(format!("{id} has no adapter here"));
            }
            out.adapter = Some(file);
        }
        Ok(out)
    }

    /// The server's arguments.
    pub(crate) fn args(&self) -> Vec<std::ffi::OsString> {
        let mut args = vec!["-m".into(), self.model.clone().into_os_string()];
        if let Some(adapter) = &self.adapter {
            args.extend(["--lora".into(), adapter.clone().into_os_string()]);
        }
        args
    }
}

/// Whether our adapter for `id` is here, with or without its model.
pub fn has_adapter(data_dir: &Path, id: &str) -> bool {
    store::model_dir(data_dir, id).is_ok_and(|dir| dir.join(ADAPTER_FILE).is_file())
}

/// The models here, `true` = with our adapter.
pub fn list(data_dir: &Path) -> Vec<(String, bool)> {
    store::list(data_dir)
        .into_iter()
        .map(|model| {
            let adapter = Weights::of(data_dir, &model.id, true).is_ok();
            (model.id, adapter)
        })
        .collect()
}

/// ONE completion of `id`: the raw answer, always under the pass's grammar.
pub fn complete(
    data_dir: &Path,
    id: &str,
    adapter: bool,
    arguments: &Value,
    pass: Pass<'_>,
    timeout: Duration,
    warm: Duration,
) -> Result<String, String> {
    let weights = Weights::of(data_dir, id, adapter)?;
    if !runtime::is_ready(data_dir) {
        return Err("no local runtime on this device yet".into());
    }
    server::global(data_dir, warm).complete(&weights, &completion(arguments, pass, timeout)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_adapter_lies_beside_its_model_and_rides_the_command_line() {
        let dir = std::env::temp_dir().join(format!("genui-weights-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("m.gguf");
        std::fs::write(&file, b"GGUFweights").unwrap();
        let spec = store::ImportSpec { id: "qwen3.5-4b".into(), name: "Qwen3.5 4B".into(), ..Default::default() };
        assert!(Weights::of(&dir, "qwen3.5-4b", false).unwrap_err().contains("not downloaded"));
        store::import(&dir, &file, &spec, |_| {}).unwrap();
        assert_eq!(list(&dir), [("qwen3.5-4b".to_string(), false)]);
        assert!(Weights::of(&dir, "qwen3.5-4b", true).unwrap_err().contains("no adapter"));
        assert_eq!(Weights::of(&dir, "qwen3.5-4b", false).unwrap().args().len(), 2);

        std::fs::write(store::model_dir(&dir, "qwen3.5-4b").unwrap().join(ADAPTER_FILE), b"GGUFadapter").unwrap();
        assert_eq!(list(&dir), [("qwen3.5-4b".to_string(), true)]);
        let args = Weights::of(&dir, "qwen3.5-4b", true).unwrap().args();
        assert_eq!((args[0].to_str(), args[2].to_str()), (Some("-m"), Some("--lora")));
        assert!(Path::new(&args[3]).ends_with("models/ui/qwen3.5-4b/adapter.gguf"));
        // The plain model stays the plain one with the adapter there.
        assert_eq!(Weights::of(&dir, "qwen3.5-4b", false).unwrap().adapter, None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
