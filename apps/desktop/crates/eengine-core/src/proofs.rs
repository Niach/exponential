//! Kani harnesses (#VAPP-312): the arithmetic and the canonical encoding
//! never panic or overflow for ANY input in their domain. Run with
//! `cargo kani -p eengine-core` (the Decimal harnesses live in dec.rs).

use alloc::vec::Vec;

use crate::cel::BinOp;
use crate::dec::{Dec, LIMIT, MAX_SCALE};
use crate::eval::arith;
use crate::value::{cve, Value};

fn any_dec() -> Dec {
    let m: i128 = kani::any();
    let s: u8 = kani::any();
    kani::assume(m.unsigned_abs() < LIMIT && s <= MAX_SCALE);
    Dec { mantissa: m, scale: s }
}

fn any_op() -> BinOp {
    match kani::any::<u8>() % 5 {
        0 => BinOp::Add,
        1 => BinOp::Sub,
        2 => BinOp::Mul,
        3 => BinOp::Div,
        _ => BinOp::Mod,
    }
}

#[kani::proof]
#[kani::unwind(300)]
fn int_arith_never_panics() {
    let (a, b): (i64, i64) = (kani::any(), kani::any());
    let _ = arith(any_op(), Value::Int(a), Value::Int(b));
}

#[kani::proof]
fn int_add_overflow_is_an_error() {
    let (a, b): (i64, i64) = (kani::any(), kani::any());
    let r = arith(BinOp::Add, Value::Int(a), Value::Int(b));
    match a.checked_add(b) {
        Some(s) => assert!(r == Ok(Value::Int(s))),
        None => assert!(r.is_err()),
    }
}

#[kani::proof]
#[kani::unwind(300)]
fn dec_div_never_panics() {
    let _ = any_dec().div(any_dec());
}

#[kani::proof]
fn dec_results_stay_in_range() {
    if let Ok(d) = any_dec().add(any_dec()) {
        assert!(d.mantissa.unsigned_abs() < LIMIT && d.scale <= MAX_SCALE);
    }
}

#[kani::proof]
fn cve_of_scalars_never_panics() {
    let mut out = Vec::new();
    cve(&Value::Int(kani::any()), &mut out);
    cve(&Value::Dec(any_dec()), &mut out);
    cve(&Value::Date(kani::any()), &mut out);
    cve(&Value::DateTime(kani::any()), &mut out);
    cve(&Value::Bool(kani::any()), &mut out);
    assert!(out.len() == 9 + 18 + 5 + 9 + 2);
}
