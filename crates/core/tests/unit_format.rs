//! Reads formatted numbers back, to check that no unit or rounding changes their size.

use proptest::prelude::*;
use slothbar_core::units::{RateUnit, UnitBase, UnitFormat};

/// The number as printed, its value in the base unit, and half of the last printed digit.
fn read_back(text: &str, base: UnitBase) -> (f64, f64, f64) {
    let (number, unit) = text.split_once(' ').expect("has a unit");
    let step: f64 = match base {
        UnitBase::Decimal => 1000.0,
        UnitBase::Binary => 1024.0,
    };
    let prefix = unit.trim_end_matches("bps").trim_end_matches("B/s");
    let prefix = prefix.trim_end_matches('B');
    assert_eq!(
        prefix.ends_with('i'),
        base == UnitBase::Binary && !prefix.is_empty(),
        "{text}"
    );
    let power = match prefix.trim_end_matches('i') {
        "" => 0,
        "k" | "K" => 1,
        "M" => 2,
        "G" => 3,
        "T" => 4,
        "P" => 5,
        other => panic!("unknown unit {other} in {text}"),
    };
    let decimals = number.split_once('.').map_or(0, |(_, digits)| digits.len());
    let shown: f64 = number.parse().expect("is a number");
    let scale = step.powi(power);
    let half = 0.5 / 10_f64.powi(i32::try_from(decimals).expect("small"));
    (shown, shown * scale, half * scale)
}

fn formats() -> impl Strategy<Value = UnitFormat> {
    (any::<bool>(), any::<bool>(), 0_u8..=5).prop_map(|(bytes, binary, precision)| UnitFormat {
        rate: if bytes {
            RateUnit::Bytes
        } else {
            RateUnit::Bits
        },
        base: if binary {
            UnitBase::Binary
        } else {
            UnitBase::Decimal
        },
        precision,
        ..UnitFormat::default()
    })
}

/// Amounts of every size are equally likely, and so are those just around a change of unit.
fn amounts() -> impl Strategy<Value = u64> {
    prop_oneof![
        (0_u32..60).prop_flat_map(|bits| 0_u64..1 << bits),
        (1_u32..6, -600_i64..600)
            .prop_map(|(power, near)| { 1000_u64.pow(power).saturating_add_signed(near) }),
        (1_u32..6, -600_i64..600)
            .prop_map(|(power, near)| { 1024_u64.pow(power).saturating_add_signed(near) }),
    ]
}

proptest! {
    #[test]
    fn a_printed_amount_is_the_measured_one(format in formats(), bytes in amounts()) {
        let text = format.bytes(bytes);
        let (shown, value, half) = read_back(&text, format.base);
        prop_assert!((value - bytes as f64).abs() <= half * 1.000_001 + 1e-6, "{} is {}", bytes, text);
        let step = if format.base == UnitBase::Binary { 1024.0 } else { 1000.0 };
        prop_assert!(shown < step || bytes as f64 >= step.powi(6), "{}", text);
    }

    #[test]
    fn a_printed_rate_is_the_measured_one(format in formats(), bytes in amounts()) {
        let rate = bytes as f64 / 1.5;
        let text = format.rate(rate);
        let expected = if format.rate == RateUnit::Bits { rate * 8.0 } else { rate };
        let (_, value, half) = read_back(&text, format.base);
        prop_assert!((value - expected).abs() <= half * 1.000_001 + 1e-6, "{} is {}", expected, text);
    }

    #[test]
    fn more_never_looks_like_less(format in formats(), a in amounts(), b in amounts()) {
        let value = |bytes| read_back(&format.bytes(bytes), format.base).1;
        prop_assert!(value(a.min(b)) <= value(a.max(b)));
    }
}
