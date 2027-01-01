//! #AOS-4: a job's local model on disk and one completion of it: the base
//! model (`models/ui/<id>/model.gguf`) with our adapter (`adapter.gguf`
//! beside it), applied by `llama-server` at run time (`--lora`). The base
//! never draws alone. Everything that depends on HOW the two are loaded is
//! here.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::local::{completion, Pass};
use crate::{base, runtime, server, store};

/// Our adapter's file beside its model.
pub const ADAPTER_FILE: &str = "adapter.gguf";

/// What a server is started with.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Weights {
    pub model: PathBuf,
    pub adapter: PathBuf,
}

impl Weights {
    /// `id`'s files here; `Err` = why not.
    pub fn of(data_dir: &Path, id: &str) -> Result<Weights, String> {
        if !has_adapter(data_dir, id) {
            return Err(format!("{id} has no adapter here"));
        }
        if store::installed(data_dir, id).is_none() {
            return Err(format!("{id} is not downloaded"));
        }
        let model = store::model_file(data_dir, id)?;
        Ok(Weights { adapter: model.with_file_name(ADAPTER_FILE), model })
    }

    /// The two files together.
    pub(crate) fn bytes(&self) -> u64 {
        [&self.model, &self.adapter].into_iter().filter_map(|file| std::fs::metadata(file).ok()).map(|file| file.len()).sum()
    }

    /// The server's arguments.
    pub(crate) fn args(&self) -> Vec<std::ffi::OsString> {
        vec!["-m".into(), self.model.clone().into(), "--lora".into(), self.adapter.clone().into()]
    }
}

/// Whether our adapter for `id` is here, with or without its model.
pub fn has_adapter(data_dir: &Path, id: &str) -> bool {
    store::model_dir(data_dir, id).is_ok_and(|dir| dir.join(ADAPTER_FILE).is_file())
}

/// The models a job can run on here ([`base::offered`]), `true` = the model
/// is there too, not only our adapter for it.
pub fn list(data_dir: &Path) -> Vec<(String, bool)> {
    let here = base::BASES.iter().filter(|base| base::offered(data_dir, base.id));
    here.map(|base| (base.id.to_string(), store::installed(data_dir, base.id).is_some())).collect()
}

/// ONE completion of `id`: the raw answer, always under the pass's grammar.
pub fn complete(
    data_dir: &Path,
    id: &str,
    arguments: &Value,
    pass: Pass<'_>,
    timeout: Duration,
    warm: Duration,
) -> Result<String, String> {
    let weights = Weights::of(data_dir, id)?;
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
        store::import(&dir, &file, &spec, |_| {}).unwrap();
        assert_eq!(list(&dir), []);
        assert!(Weights::of(&dir, "qwen3.5-4b").unwrap_err().contains("no adapter"));

        std::fs::write(store::model_dir(&dir, "qwen3.5-4b").unwrap().join(ADAPTER_FILE), b"GGUFadapter").unwrap();
        assert_eq!(list(&dir), [("qwen3.5-4b".to_string(), true)]);
        let args = Weights::of(&dir, "qwen3.5-4b").unwrap().args();
        assert_eq!((args[0].to_str(), args[2].to_str()), (Some("-m"), Some("--lora")));
        assert!(Path::new(&args[3]).ends_with("models/ui/qwen3.5-4b/adapter.gguf"));
        store::remove(&dir, "qwen3.5-4b").unwrap();
        assert_eq!(list(&dir), [("qwen3.5-4b".to_string(), false)], "the adapter stays, its model can be downloaded");
        assert!(Weights::of(&dir, "qwen3.5-4b").unwrap_err().contains("not downloaded"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
