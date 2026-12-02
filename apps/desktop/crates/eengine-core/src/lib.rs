//! eengine-core (#VAPP-312): the pure App Express interpreter of engine 1.
//! `no_std` + `alloc`: no I/O, no floats, no threads, no clock. It reads
//! the format 7 IR, checks it (`check`), runs an action as one transaction
//! (`run`) and computes the state root and log entry hash. Every host
//! (desktop, phones over FFI, the web over wasm, a zkVM guest) wraps it.
//! The spec is `docs/spec/apps.md` Part I; the cases are
//! `packages/eengine/fixtures/express-*.json` (tests/fixtures.rs).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod cel;
pub mod check;
pub mod dec;
pub mod envelope;
pub mod eval;
pub mod ir;
pub mod log;
pub mod packtest;
#[cfg(kani)]
mod proofs;
pub mod root;
pub mod run;
pub mod typeck;
pub mod value;

/// The engine version this crate implements (`engine` in the envelope).
pub const ENGINE: u64 = 1;
