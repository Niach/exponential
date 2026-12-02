//! Kani harnesses (#VAPP-312): no panic and no silent overflow in the
//! arithmetic and the canonical encoding. Run with
//! `cargo kani -p eengine-core` (more Decimal harnesses live in dec.rs).
//! The 256-bit paths (`Dec::add` past i128, `mul`, `div`) are bounded to
//! small scales here: unbounded they exceed CBMC's budget; the fixtures
//! cover their full range. `%` is `i64::checked_rem` (a symbolic 64-bit
//! remainder is past the budget too). Verified 2026-12-02 with Kani 0.68:
//! every harness here and in dec.rs SUCCESSFUL.

use alloc::vec::Vec;

use crate::cel::BinOp;
use crate::dec::{Dec, LIMIT, MAX_SCALE};
use crate::eval::int_arith;
use crate::value::{cve, Value};

fn small_scale_dec() -> Dec {
    let m: i64 = kani::any();
    let s: u8 = kani::any();
    kani::assume(s <= 2);
    Dec { mantissa: m as i128, scale: s }
}

fn int_case(op: BinOp, exact: fn(i64, i64) -> Option<i64>) {
    let (a, b): (i64, i64) = (kani::any(), kani::any());
    match exact(a, b) {
        Some(v) => assert!(int_arith(op, a, b) == Ok(v)),
        None => assert!(int_arith(op, a, b).is_err()),
    }
}

#[kani::proof]
fn int_add_is_exact_or_an_error() {
    int_case(BinOp::Add, i64::checked_add);
}

#[kani::proof]
fn int_sub_is_exact_or_an_error() {
    int_case(BinOp::Sub, i64::checked_sub);
}

#[kani::proof]
fn int_mul_is_exact_or_an_error() {
    int_case(BinOp::Mul, i64::checked_mul);
}

#[kani::proof]
#[kani::unwind(70)]
fn dec_add_small_scales_in_range() {
    if let Ok(d) = small_scale_dec().add(small_scale_dec()) {
        assert!(d.mantissa.unsigned_abs() < LIMIT && d.scale <= MAX_SCALE);
    }
}

#[kani::proof]
fn cve_of_scalars_never_panics() {
    let mut out = Vec::new();
    cve(&Value::Int(kani::any()), &mut out);
    cve(&Value::Date(kani::any()), &mut out);
    cve(&Value::DateTime(kani::any()), &mut out);
    cve(&Value::Bool(kani::any()), &mut out);
    assert!(out.len() == 9 + 5 + 9 + 2);
}
