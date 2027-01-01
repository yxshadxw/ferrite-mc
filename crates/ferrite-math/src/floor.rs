//! Floor and ceiling straight to `i32`.
//!
//! The x86-64 baseline has no rounding instruction, so `v.floor() as i32` calls into the C
//! library. These give the same integer for every input with a truncating conversion and one
//! comparison, which matters where every entity turns its box into block positions each tick.

/// `floor` and `ceil` as block coordinates.
pub trait FloorInt: Copy {
    /// Exactly `self.floor() as i32`, saturating and with zero for NaN.
    fn floor_i32(self) -> i32;
    /// Exactly `self.ceil() as i32`, saturating and with zero for NaN.
    fn ceil_i32(self) -> i32;
}

macro_rules! floor_int {
    ($float:ty) => {
        impl FloorInt for $float {
            #[inline(always)]
            fn floor_i32(self) -> i32 {
                let whole = self as i32;
                whole.saturating_sub(i32::from(self < whole as $float))
            }

            #[inline(always)]
            fn ceil_i32(self) -> i32 {
                let whole = self as i32;
                whole.saturating_add(i32::from(self > whole as $float))
            }
        }
    };
}

floor_int!(f64);
floor_int!(f32);

#[cfg(test)]
mod tests {
    use super::*;

    fn same64(v: f64) {
        assert_eq!(v.floor_i32(), v.floor() as i32, "floor {v:?}");
        assert_eq!(v.ceil_i32(), v.ceil() as i32, "ceil {v:?}");
    }

    fn same32(v: f32) {
        assert_eq!(v.floor_i32(), v.floor() as i32, "floor {v:?}");
        assert_eq!(v.ceil_i32(), v.ceil() as i32, "ceil {v:?}");
    }

    #[test]
    fn matches_the_library_at_every_edge() {
        let edges = [
            0.0,
            0.5,
            1.0,
            1.0 - f64::EPSILON / 2.0,
            f64::MIN_POSITIVE,
            5e-324,
            64.0,
            29_999_984.0,
            f64::from(i32::MAX),
            f64::from(i32::MAX) + 0.5,
            f64::from(i32::MAX) + 1.0,
            f64::from(i32::MIN),
            1e300,
            f64::INFINITY,
            f64::NAN,
        ];
        for edge in edges {
            for v in [edge, -edge] {
                for v in [v, v.next_up(), v.next_down(), v + 0.5, v - 0.5] {
                    same64(v);
                    same32(v as f32);
                    same32((v as f32).next_up());
                    same32((v as f32).next_down());
                }
            }
        }
    }

    #[test]
    fn matches_the_library_for_any_bits_and_for_coordinates() {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        for _ in 0..200_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            same64(f64::from_bits(seed));
            same32(f32::from_bits(seed as u32));
            let near = (seed as i32) as f64 / 64.0;
            same64(near);
            same32(near as f32);
        }
    }
}
