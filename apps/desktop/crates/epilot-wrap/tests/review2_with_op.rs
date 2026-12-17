//! #EXP-2840: `review2.rs` again, every ui call of a test inside one op
//! call (`common::with_op`): its guarantees hold on the reuse path too.

#[path = "review2.rs"]
mod suite;
