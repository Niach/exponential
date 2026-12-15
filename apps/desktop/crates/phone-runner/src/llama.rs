//! llama.cpp as a [`ChatModel`] (feature `llama`): a catalog GGUF on the CPU.
//! One context lives as long as the model. Each call renders the whole chat
//! ([`crate::prompt`]) but reads only what the context does not hold yet
//! ([`crate::reuse`]); a failed call empties it, a stopped one leaves what
//! was read.

use std::num::NonZeroU32;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::context::session::{LlamaStateSeqFlags, SeqState};
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::LlamaToken;

use crate::catalog::ModelSpec;
use crate::chat::{Chat, ChatModel, ModelReply};
use crate::prompt::{self, Dialect, VisibleText};
use crate::reuse::{Memory, PrefixCache};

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

/// What one call cost.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CallStats {
    /// The whole prompt, in tokens.
    pub prompt: usize,
    /// How many of them the context already held.
    pub reused: usize,
    /// How many were read.
    pub prefilled: usize,
    pub prefill_time: Duration,
    pub generated: usize,
    pub generate_time: Duration,
}

/// The living context and what it holds.
struct Session {
    memory: ContextMemory,
    cache: PrefixCache<ContextMemory>,
}

pub struct Llama {
    id: String,
    // Declared before `model`, so it drops first: the context points into
    // the model (see `open`).
    session: Mutex<Option<Session>>,
    // Boxed: its address is the context's and must not move with `Llama`.
    model: Box<LlamaModel>,
    dialect: Dialect,
    context: u32,
    threads: i32,
    greedy: bool,
    last_call: Mutex<CallStats>,
}

impl Llama {
    /// Load `spec`'s file from `path` (blocks for a few seconds).
    pub fn load(spec: &ModelSpec, path: &Path) -> Result<Llama, String> {
        // Before anything of llama.cpp runs: it would crash on such a phone.
        if let Some(reason) = crate::support::unsupported() {
            return Err(reason.to_string());
        }
        let backend = backend()?;
        let params = if SIMULATOR {
            LlamaModelParams::default().with_n_gpu_layers(0)
        } else {
            LlamaModelParams::default()
        };
        let model = LlamaModel::load_from_file(backend, path, &params)
            .map_err(|err| format!("could not load {}: {err}", spec.name))?;
        Ok(Llama {
            id: spec.id.to_string(),
            session: Mutex::new(None),
            model: Box::new(model),
            dialect: spec.dialect,
            context: spec.context,
            threads: crate::cores::model_threads() as i32,
            greedy: false,
            last_call: Mutex::new(CallStats::default()),
        })
    }

    /// Always take the likeliest token: the same chat, the same answer
    /// (benchmarks).
    pub fn greedy(mut self) -> Llama {
        self.greedy = true;
        self
    }

    /// The threads the model runs on.
    pub fn threads(&self) -> i32 {
        self.threads
    }

    /// What the last finished call cost.
    pub fn last_call(&self) -> CallStats {
        *self.last_call.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Drop the context: the next call reads its whole prompt.
    pub fn forget(&self) {
        *self.session() = None;
    }

    fn session(&self) -> std::sync::MutexGuard<'_, Option<Session>> {
        self.session.lock().unwrap_or_else(|poisoned| {
            // A call panicked half-way: what its context holds is unknown.
            let mut session = poisoned.into_inner();
            *session = None;
            self.session.clear_poison();
            session
        })
    }

    fn open(&self) -> Result<Session, String> {
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(self.context))
            .with_n_batch(BATCH as u32)
            .with_n_threads(self.threads)
            .with_n_threads_batch(self.threads)
            .with_offload_kqv(!SIMULATOR)
            .with_op_offload(!SIMULATOR);
        let context = self
            .model
            .new_context(backend()?, params)
            .map_err(|err| format!("no context: {err}"))?;
        // SAFETY: only the lifetime changes. The model is boxed and never
        // replaced, so it stays where the context points, and `session`
        // drops before `model`.
        let context = unsafe { std::mem::transmute::<LlamaContext<'_>, LlamaContext<'static>>(context) };
        Ok(Session {
            memory: ContextMemory {
                context,
                batch: LlamaBatch::new(BATCH, 1),
            },
            cache: PrefixCache::default(),
        })
    }
}

/// Sequence 0 of a llama.cpp context.
struct ContextMemory {
    context: LlamaContext<'static>,
    batch: LlamaBatch<'static>,
}

impl Memory for ContextMemory {
    type Token = LlamaToken;
    /// Only the recurrent part: the attention cache keeps its cells and just
    /// drops the tail.
    type State = SeqState;

    fn decode(&mut self, tokens: &[LlamaToken], pos: usize, answer: bool) -> Result<(), String> {
        self.batch.clear();
        for (offset, token) in tokens.iter().enumerate() {
            let logits = answer && offset + 1 == tokens.len();
            self.batch
                .add(*token, (pos + offset) as i32, &[0], logits)
                .map_err(|err| err.to_string())?;
        }
        self.context
            .decode(&mut self.batch)
            .map_err(|err| format!("the model failed: {err}"))
    }

    fn truncate(&mut self, len: usize) -> bool {
        self.context.kv_cache_seq_rm(0, Some(len as u32), None).is_ok()
    }

    fn save(&mut self) -> Option<SeqState> {
        self.context.state_seq_get(0, LlamaStateSeqFlags::PARTIAL_ONLY).ok()
    }

    fn restore(&mut self, state: &SeqState, len: usize) -> bool {
        self.context.state_seq_set(state, 0).is_ok() && self.truncate(len)
    }

    fn clear(&mut self) {
        self.context.clear_kv_cache();
    }
}

impl ChatModel for Llama {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn respond(&self, chat: &Chat, emit: &mut dyn FnMut(&str), stop: &AtomicBool) -> Result<ModelReply, String> {
        let prompt = prompt::render(self.dialect, chat);
        let vocab = self.model.vocab();
        // ChatML has no BOS; the control tokens in the template are parsed.
        let mut tokens = Vec::new();
        let mut cuts = Vec::new();
        for part in prompt.parts() {
            if !tokens.is_empty() {
                cuts.push(tokens.len());
            }
            tokens.extend(vocab.tokenize(part.as_bytes(), false, true));
        }
        let budget = self.context as usize;
        if tokens.len() + 64 > budget {
            return Err(format!(
                "the conversation is too long for this model ({} tokens)",
                tokens.len()
            ));
        }
        let started = Instant::now();
        let mut session = self.session();
        if session.is_none() {
            *session = Some(self.open()?);
        }
        let Session { memory, cache } = session.as_mut().expect("opened above");
        let prefill = cache.prefill(memory, &tokens, &cuts, BATCH, &|| stop.load(Ordering::SeqCst))?;
        if !prefill.complete {
            return Ok(ModelReply::default());
        }
        let mut stats = CallStats {
            prompt: tokens.len(),
            reused: prefill.reused,
            prefilled: prefill.decoded,
            prefill_time: started.elapsed(),
            ..CallStats::default()
        };
        let started = Instant::now();

        let mut sampler = if self.greedy {
            LlamaSampler::greedy()
        } else {
            // Qwen 3.5's recommended non-thinking sampling.
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos());
            LlamaSampler::chain_simple([
                LlamaSampler::top_k(20),
                LlamaSampler::top_p(0.8, 1),
                LlamaSampler::temp(0.7),
                LlamaSampler::dist(seed),
            ])
        };
        let mut raw = String::new();
        let mut bytes = Vec::new();
        let mut visible = VisibleText::new();
        for _ in 0..MAX_ANSWER_TOKENS {
            if stop.load(Ordering::SeqCst) || cache.len() + 1 >= budget {
                break;
            }
            let token = sampler.sample(&memory.context, memory.batch.n_tokens() - 1);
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
            cache.push(memory, token)?;
            stats.generated += 1;
        }
        let rest = visible.finish();
        if !rest.is_empty() {
            emit(&rest);
        }
        stats.generate_time = started.elapsed();
        *self.last_call.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = stats;
        Ok(prompt::parse_reply(&raw))
    }
}
