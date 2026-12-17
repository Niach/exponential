//! #EXP-2840: `review4.rs` again, every ui call of a test inside one op
//! call (`common::with_op`): its guarantees hold on the reuse path too.

#[path = "review4.rs"]
mod suite;
