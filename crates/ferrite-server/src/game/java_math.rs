//! `Math.sin` and `Math.cos` as the JVM computes them.
//!
//! HotSpot rounds nearly every result correctly, while the C library of the platform is a last
//! bit off for some 3% of the angles. World generation compares such values with zero (an
//! iceberg whose ellipse is a circle, for example), so that bit moves whole layers of blocks.

/// An unevaluated sum of two numbers, the second far smaller than the first.
type Double = (f64, f64);

fn exact_sum(a: f64, b: f64) -> Double {
    let sum = a + b;
    let rest = sum - a;
    (sum, (a - (sum - rest)) + (b - rest))
}

fn add(a: Double, b: Double) -> Double {
    let (high, error) = exact_sum(a.0, b.0);
    let (low, tail) = exact_sum(a.1, b.1);
    let (high, error) = exact_sum(high, error + low);
    exact_sum(high, error + tail)
}

fn multiply(a: Double, b: Double) -> Double {
    let product = a.0 * b.0;
    let error = a.0.mul_add(b.0, -product);
    exact_sum(product, error + (a.0 * b.1 + a.1 * b.0))
}

fn divide(a: Double, by: f64) -> Double {
    let quotient = a.0 / by;
    let rest = (-quotient).mul_add(by, a.0) + a.1;
    exact_sum(quotient, rest / by)
}

/// The Taylor series that starts at `term`, each next term being `-square / (n * (n + 1))` of
/// the one before.
fn series(mut term: Double, square: Double, mut n: f64) -> f64 {
    let mut sum = term;
    for _ in 0..13 {
        term = divide(multiply(term, square), -(n * (n + 1.0)));
        n += 2.0;
        sum = add(sum, term);
    }
    sum.0 + sum.1
}

/// `(Math.sin(angle), Math.cos(angle))` for the angles of world generation, a few turns at most.
pub(super) fn sin_cos(angle: f64) -> (f64, f64) {
    /// Half of pi in three parts.
    const QUARTER_TURN: [u64; 3] = [
        0x3FF9_21FB_5444_2D18,
        0x3C91_A626_3314_5C07,
        0xB91F_1976_B7ED_8FBC,
    ];
    let turns = (angle / f64::from_bits(QUARTER_TURN[0])).round();
    let mut rest = (angle, 0.0);
    for part in QUARTER_TURN.map(f64::from_bits) {
        let product = turns * part;
        rest = add(rest, (-product, -turns.mul_add(part, -product)));
    }
    let square = multiply(rest, rest);
    let sin = series(rest, square, 2.0);
    let cos = series((1.0, 0.0), square, 1.0);
    match (turns as i64).rem_euclid(4) {
        0 => (sin, cos),
        1 => (cos, -sin),
        2 => (-sin, -cos),
        _ => (-cos, sin),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The results of Java 25, bit for bit.
    #[test]
    fn the_sine_and_cosine_are_those_of_the_jvm() {
        for (angle, sin, cos) in [
            (
                3.494_341_198_045_426,
                0xBFD6_1C51_8140_FC74,
                0xBFEE_0797_6C16_1517,
            ),
            (
                2.476_742_872_247_756,
                0x3FE3_BDFA_E052_3E9B,
                0xBFE9_2F2E_7BEF_6F03,
            ),
            (0.1, 0x3FB9_8EAE_CB8B_CB2C, 0x3FEF_D712_F9A8_17C1),
            (1.0, 0x3FEA_ED54_8F09_0CEE, 0x3FE1_4A28_0FB5_068C),
            (4.0, 0xBFE8_37B9_DDDC_1EAE, 0xBFE4_EAA6_06DB_24C1),
            (5.5, 0xBFE6_93C9_4E0A_B057, 0x3FE6_AD6C_3C07_D448),
            (6.2, 0xBFB5_4558_DBBE_CD1D, 0x3FEF_E3AC_4079_A9CE),
            (0.0, 0, 0x3FF0_0000_0000_0000),
        ] {
            let (s, c) = sin_cos(angle);
            assert_eq!((s.to_bits(), c.to_bits()), (sin, cos), "{angle}");
        }
    }
}
