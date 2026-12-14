//! The models a phone may download: pinned by Hugging Face commit and
//! SHA-256, never shipped in the app or the repo. Every entry's licence
//! allows commercial use.
//!
//! #ARC-27: an entry is a BUNDLE, one download unit: the base model plus
//! its LoRA adapters ([`AdapterSpec`]), each file pinned on its own, one
//! consent for the whole bundle (the consent screen is unchanged).
//!
//! Qwen 3.5 (Apache-2.0) because its small sizes call tools reliably in its
//! own template (`prompt::Dialect::Qwen35`) and llama.cpp runs its hybrid
//! architecture on the CPU. Gemma 4 E2B (Apache-2.0) is the next candidate
//! once its function-calling format has a dialect here.

use crate::prompt::Dialect;

/// One downloadable model.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelSpec {
    /// Stable id (`qwen3.5-2b`): what a host stores and passes back.
    pub id: &'static str,
    /// What a person reads.
    pub name: &'static str,
    /// The file under the store's `models/` dir.
    pub file: &'static str,
    /// Pinned to a commit, so the bytes behind it never change.
    pub url: &'static str,
    /// Lowercase hex SHA-256 of the whole file.
    pub sha256: &'static str,
    pub bytes: u64,
    /// SPDX id.
    pub licence: &'static str,
    pub dialect: Dialect,
    /// The context the runner opens (tokens).
    pub context: u32,
    /// The least RAM (bytes) a phone should have to run it.
    pub min_ram: u64,
    /// LoRA adapters that come with it (#ARC-27): downloaded, verified and
    /// removed together with the base.
    pub adapters: &'static [AdapterSpec],
}

/// A LoRA adapter (GGUF) for one base model, pinned like the base.
#[derive(Clone, Debug, PartialEq)]
pub struct AdapterSpec {
    /// Stable id within its bundle (`a2ui`).
    pub id: &'static str,
    /// The file under the store's `models/` dir.
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
    /// SPDX id.
    pub licence: &'static str,
}

/// One pinned file of a bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilePin {
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

impl ModelSpec {
    /// Every file of the bundle: the base first, then its adapters.
    pub fn files(&self) -> Vec<FilePin> {
        let base = FilePin {
            file: self.file,
            url: self.url,
            sha256: self.sha256,
            bytes: self.bytes,
        };
        std::iter::once(base)
            .chain(self.adapters.iter().map(|a| FilePin {
                file: a.file,
                url: a.url,
                sha256: a.sha256,
                bytes: a.bytes,
            }))
            .collect()
    }

    /// The whole bundle's download size.
    pub fn total_bytes(&self) -> u64 {
        self.files().iter().map(|f| f.bytes).sum()
    }

    pub fn adapter(&self, id: &str) -> Option<&'static AdapterSpec> {
        self.adapters.iter().find(|a| a.id == id)
    }
}

const GIB: u64 = 1 << 30;

pub const MODELS: &[ModelSpec] = &[
    ModelSpec {
        id: "qwen3.5-2b",
        name: "Qwen 3.5 2B",
        file: "Qwen3.5-2B-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/resolve/f6d5376be1edb4d416d56da11e5397a961aca8ae/Qwen3.5-2B-Q4_K_M.gguf",
        sha256: "aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223",
        bytes: 1_280_835_840,
        licence: "Apache-2.0",
        dialect: Dialect::Qwen35,
        context: 4096,
        min_ram: 6 * GIB,
        adapters: &[],
    },
    ModelSpec {
        id: "qwen3.5-0.8b",
        name: "Qwen 3.5 0.8B",
        file: "Qwen3.5-0.8B-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-0.8B-GGUF/resolve/6ab461498e2023f6e3c1baea90a8f0fe38ab64d0/Qwen3.5-0.8B-Q4_K_M.gguf",
        sha256: "bd258782e35f7f458f8aced1adc053e6e92e89bc735ba3be89d38a06121dc517",
        bytes: 532_517_120,
        licence: "Apache-2.0",
        dialect: Dialect::Qwen35,
        context: 4096,
        min_ram: 3 * GIB,
        adapters: &[],
    },
];

pub fn find(id: &str) -> Option<&'static ModelSpec> {
    MODELS.iter().find(|spec| spec.id == id)
}

/// The largest model a phone with `ram` bytes runs comfortably (the
/// smallest when none fits).
pub fn recommended(ram: u64) -> &'static ModelSpec {
    MODELS
        .iter()
        .filter(|spec| spec.min_ram <= ram)
        .max_by_key(|spec| spec.total_bytes())
        .unwrap_or_else(|| {
            MODELS
                .iter()
                .min_by_key(|spec| spec.total_bytes())
                .expect("the catalog is not empty")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_is_pinned() {
        for spec in MODELS {
            assert_eq!(spec.sha256.len(), 64, "{}", spec.id);
            assert!(
                spec.sha256
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                "{}",
                spec.id
            );
            assert!(spec.url.starts_with("https://"), "{}", spec.id);
            assert!(spec.url.ends_with(spec.file), "{}", spec.id);
            // A commit, not a branch.
            assert!(!spec.url.contains("/resolve/main/"), "{}", spec.id);
            assert!(["Apache-2.0", "MIT"].contains(&spec.licence), "{}", spec.id);
            assert_eq!(find(spec.id), Some(spec));
            // #ARC-27: every adapter of a bundle is pinned the same way;
            // a public catalog carries only weights we may distribute.
            for adapter in spec.adapters {
                assert_eq!(adapter.sha256.len(), 64, "{}/{}", spec.id, adapter.id);
                assert!(adapter.url.starts_with("https://"), "{}/{}", spec.id, adapter.id);
                assert!(adapter.url.ends_with(adapter.file), "{}/{}", spec.id, adapter.id);
                assert!(!adapter.url.contains("/resolve/main/"), "{}/{}", spec.id, adapter.id);
                assert!(
                    ["Apache-2.0", "MIT"].contains(&adapter.licence),
                    "{}/{}",
                    spec.id,
                    adapter.id
                );
            }
            let names: std::collections::BTreeSet<_> = spec.files().iter().map(|f| f.file).collect();
            assert_eq!(names.len(), spec.files().len(), "{}: one file name per file", spec.id);
        }
    }

    #[test]
    fn small_phones_get_the_small_model() {
        assert_eq!(recommended(8 * GIB).id, "qwen3.5-2b");
        assert_eq!(recommended(4 * GIB).id, "qwen3.5-0.8b");
        assert_eq!(recommended(GIB).id, "qwen3.5-0.8b");
    }
}
