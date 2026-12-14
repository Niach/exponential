//! llama.cpp as a [`ChatModel`] (feature `llama`): a catalog GGUF on the CPU.
//! Each answer renders the whole chat ([`crate::prompt`]) into a fresh
//! context: a phone's conversations are short, and no KV state outlives a
//! call, so a stopped or failed turn leaves nothing behind.

use std::num::NonZeroU32;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::sampling::LlamaSampler;

use crate::catalog::ModelSpec;
use crate::chat::{Chat, ChatModel, ModelReply};
use crate::prompt::{self, Dialect, VisibleText};

/// The most tokens one answer may produce.
pub const MAX_ANSWER_TOKENS: usize = 768;
const BATCH: usize = 512;
/// The iOS simulator's Metal computes garbage for llama.cpp's kernels: run
/// on its CPU there (devices and the Mac use the GPU).
const SIMULATOR: bool = cfg!(all(target_os = "ios", target_abi = "sim"));

/// llama.cpp's process-wide backend (initialised once, logs off).
fn backend() -> Result<&'static LlamaBackend, String> {
    static BACKEND: OnceLock<Result<LlamaBackend, String>> = OnceLock::new();
    BACKEND
        .get_or_init(|| {
            let mut backend = LlamaBackend::init().map_err(|err| format!("llama.cpp did not start: {err}"))?;
            backend.void_logs();
            Ok(backend)
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub struct Llama {
    id: String,
    model: LlamaModel,
    dialect: Dialect,
    context: u32,
    threads: i32,
}

impl Llama {
    /// Load `spec`'s file from `path` (blocks for a few seconds).
    pub fn load(spec: &ModelSpec, path: &Path) -> Result<Llama, String> {
        let backend = backend()?;
        let params = if SIMULATOR {
            LlamaModelParams::default().with_n_gpu_layers(0)
        } else {
            LlamaModelParams::default()
        };
        let model = LlamaModel::load_from_file(backend, path, &params)
            .map_err(|err| format!("could not load {}: {err}", spec.name))?;
        // The big cores: leave the rest to the UI and audio.
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let threads = cores.clamp(2, 6) as i32 - i32::from(cores > 4);
        Ok(Llama {
            id: spec.id.to_string(),
            model,
            dialect: spec.dialect,
            context: spec.context,
            threads,
        })
    }
}

impl ChatModel for Llama {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn respond(&self, chat: &Chat, emit: &mut dyn FnMut(&str), stop: &AtomicBool) -> Result<ModelReply, String> {
        let backend = backend()?;
        let prompt = prompt::render(self.dialect, chat);
        let vocab = self.model.vocab();
        // ChatML has no BOS; the control tokens in the template are parsed.
        let tokens = vocab.tokenize(prompt.as_bytes(), false, true);
        let budget = self.context as usize;
        if tokens.len() + 64 > budget {
            return Err(format!(
                "the conversation is too long for this model ({} tokens)",
                tokens.len()
            ));
        }
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(self.context))
            .with_n_batch(BATCH as u32)
            .with_n_threads(self.threads)
            .with_n_threads_batch(self.threads)
            .with_offload_kqv(!SIMULATOR)
            .with_op_offload(!SIMULATOR);
        let mut ctx = self
            .model
            .new_context(backend, params)
            .map_err(|err| format!("no context: {err}"))?;

        let mut batch = LlamaBatch::new(BATCH, 1);
        for (chunk_index, chunk) in tokens.chunks(BATCH).enumerate() {
            if stop.load(Ordering::SeqCst) {
                return Ok(ModelReply::default());
            }
            batch.clear();
            let base = chunk_index * BATCH;
            for (offset, token) in chunk.iter().enumerate() {
                let pos = base + offset;
                batch
                    .add(*token, pos as i32, &[0], pos + 1 == tokens.len())
                    .map_err(|err| err.to_string())?;
            }
            ctx.decode(&mut batch)
                .map_err(|err| format!("the model failed: {err}"))?;
        }

        // Qwen 3.5's recommended non-thinking sampling.
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let mut sampler = LlamaSampler::chain_simple([
            LlamaSampler::top_k(20),
            LlamaSampler::top_p(0.8, 1),
            LlamaSampler::temp(0.7),
            LlamaSampler::dist(seed),
        ]);
        let mut raw = String::new();
        let mut bytes = Vec::new();
        let mut visible = VisibleText::new();
        let mut pos = tokens.len();
        for _ in 0..MAX_ANSWER_TOKENS {
            if stop.load(Ordering::SeqCst) || pos + 1 >= budget {
                break;
            }
            let token = sampler.sample(&ctx, batch.n_tokens() - 1);
            sampler.accept(token);
            if vocab.is_eog(token) {
                break;
            }
            // A piece may end mid-character: keep the bytes until they decode.
            vocab.token_to_piece_into(token, &mut bytes, false, None);
            let piece = match std::str::from_utf8(&bytes) {
                Ok(text) => {
                    let text = text.to_string();
                    bytes.clear();
                    text
                }
                Err(err) if err.error_len().is_none() => String::new(),
                Err(_) => {
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    bytes.clear();
                    text
                }
            };
            raw.push_str(&piece);
            let shown = visible.push(&piece);
            if !shown.is_empty() {
                emit(&shown);
            }
            batch.clear();
            batch
                .add(token, pos as i32, &[0], true)
                .map_err(|err| err.to_string())?;
            ctx.decode(&mut batch)
                .map_err(|err| format!("the model failed: {err}"))?;
            pos += 1;
        }
        let rest = visible.finish();
        if !rest.is_empty() {
            emit(&rest);
        }
        Ok(prompt::parse_reply(&raw))
    }
}
