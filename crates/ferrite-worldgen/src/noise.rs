//! Vanilla-compatible Perlin (`ImprovedNoise`) and `NormalNoise` (`DoublePerlinNoise`).

use crate::random::{NoiseFactory, NoiseRandom, XoroshiroRandom};

/// Vanilla's `ImprovedNoise` (3D Perlin noise with permutation table and random origin offset).
#[derive(Debug, Clone)]
pub struct ImprovedNoise {
    pub xo: f64,
    pub yo: f64,
    pub zo: f64,
    yo_i: i32,
    yo_dy: f64,
    yo_v: f64,
    p: [u8; 256],
}

#[derive(Clone, Copy, Default)]
struct OctaveXz {
    a: i32,
    b: i32,
    zi: i32,
    dx: f64,
    dz: f64,
    u: f64,
    w: f64,
}

#[inline]
fn smoothstep(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Truncation toward zero for wrapped noise coordinates (always in `i32` range).
/// The SSE2 intrinsic avoids the saturating-conversion checks Rust's `as i32` emits on a
/// baseline x86-64 target.
#[inline(always)]
fn trunc_i32(v: f64) -> i32 {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: SSE2 is baseline on x86_64; callers guarantee `v` fits in `i32`.
        return unsafe { core::arch::x86_64::_mm_cvttsd_si32(core::arch::x86_64::_mm_set_sd(v)) };
    }
    #[allow(unreachable_code)]
    {
        v as i32
    }
}

/// `v.floor()` for coordinate values that fit in `i32` (every wrapped noise coordinate does).
/// A truncating fixup avoids the out-of-line `floor` call the baseline x86-64 target emits.
#[inline(always)]
fn floor_i(v: f64) -> i32 {
    let i = trunc_i32(v);
    i - i32::from(v - f64::from(i) < 0.0)
}

/// [`floor_i`] for the fractional part: returns `(floor, v - floor)`.
#[inline(always)]
fn floor_split(v: f64) -> (i32, f64) {
    let i = trunc_i32(v);
    let frac = v - f64::from(i);
    let neg = i32::from(frac < 0.0);
    (i - neg, frac + f64::from(neg))
}

#[inline(always)]
fn floor_f(v: f64) -> f64 {
    let i = trunc_i32(v);
    f64::from(i - i32::from(v - f64::from(i) < 0.0))
}

/// Bit-exact IEEE-754 trilinear interpolation: evaluates all 4 X-lerps in a single AVX2 `__m256d`
/// vector op (without FMA) so results remain identical to scalar `a + t * (b - a)` to the last ULP.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn trilerp(
    u: f64,
    v: f64,
    w: f64,
    x00: f64,
    x10: f64,
    x01: f64,
    x11: f64,
    y00: f64,
    y10: f64,
    y01: f64,
    y11: f64,
) -> f64 {
    #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
    {
        use core::arch::x86_64::*;
        // SAFETY: `target_feature = "avx2"` is enabled at compile time.
        unsafe {
            let a = _mm256_setr_pd(x00, x01, y00, y01);
            let b = _mm256_setr_pd(x10, x11, y10, y11);
            let uv = _mm256_set1_pd(u);
            // Exact IEEE-754 `a + u * (b - a)` across all 4 lanes in parallel.
            let l = _mm256_add_pd(a, _mm256_mul_pd(uv, _mm256_sub_pd(b, a)));
            let mut lanes = [0.0f64; 4];
            _mm256_storeu_pd(lanes.as_mut_ptr(), l);
            let m0 = lerp(v, lanes[0], lanes[1]);
            let m1 = lerp(v, lanes[2], lanes[3]);
            return lerp(w, m0, m1);
        }
    }
    #[allow(unreachable_code)]
    {
        let l0 = lerp(u, x00, x10);
        let l1 = lerp(u, x01, x11);
        let l2 = lerp(u, y00, y10);
        let l3 = lerp(u, y01, y11);
        let m0 = lerp(v, l0, l1);
        let m1 = lerp(v, l2, l3);
        lerp(w, m0, m1)
    }
}

#[inline]
fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}

/// Multiply-free Perlin 12-direction gradient dot product (identical to vanilla `SimplexNoise.GRADIENT`).
/// Eliminates the 384-byte `GRADS` LUT load and 3 `f64` multiplications per corner (24 muls/sample).
#[inline(always)]
fn grad_dot(hash: u8, x: f64, y: f64, z: f64) -> f64 {
    match hash & 15 {
        0 | 12 => x + y,
        1 | 14 => -x + y,
        2 => x - y,
        3 => -x - y,
        4 => x + z,
        5 => -x + z,
        6 => x - z,
        7 => -x - z,
        8 => y + z,
        9 | 13 => -y + z,
        10 => y - z,
        _ => -y - z, // 11 | 15
    }
}

impl ImprovedNoise {
    pub fn new<R: NoiseRandom>(rng: &mut R) -> Self {
        let xo = rng.next_double() * 256.0;
        let yo = rng.next_double() * 256.0;
        let zo = rng.next_double() * 256.0;
        let mut p = [0u8; 256];
        for (i, slot) in p.iter_mut().enumerate() {
            *slot = i as u8;
        }
        for i in 0..256 {
            let j = rng.next_int_bound((256 - i) as i32) as usize + i;
            p.swap(i, j);
        }
        let yo_f = floor_f(yo);
        let yo_i = yo_f as i32;
        let yo_dy = yo - yo_f;
        let yo_v = smoothstep(yo_dy);
        Self {
            xo,
            yo,
            zo,
            yo_i,
            yo_dy,
            yo_v,
            p,
        }
    }

    #[inline]
    fn p(&self, i: i32) -> u8 {
        self.p[(i & 255) as usize]
    }

    #[inline]
    pub fn sample(&self, x: f64, y: f64, z: f64) -> f64 {
        if y == 0.0 {
            self.sample_2d_xz(x, z)
        } else {
            self.sample_inner(x, y, z, 0.0, 0.0, false)
        }
    }

    /// Bit-exact 4-wide X-lane 2D noise evaluation at a shared `z`.
    /// Uses runtime-detected AVX2 (`__m256d`, IEEE-754 mul/add without FMA) on x86-64
    /// so it is safe on all CPUs (zero SIGILL risk) and bit-identical to 4 scalar calls.
    #[inline]
    pub fn sample_2d_xz_4x(&self, xs: [f64; 4], z: f64) -> [f64; 4] {
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 support verified at runtime above.
            return unsafe { self.sample_2d_xz_4x_avx2(xs, z) };
        }
        [
            self.sample_2d_xz(xs[0], z),
            self.sample_2d_xz(xs[1], z),
            self.sample_2d_xz(xs[2], z),
            self.sample_2d_xz(xs[3], z),
        ]
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn sample_2d_xz_4x_avx2(&self, xs: [f64; 4], z: f64) -> [f64; 4] {
        use core::arch::x86_64::*;
        let zr = z + self.zo;
        let (zi, dz) = floor_split(zr);
        let dy_grad = self.yo_dy;
        let yi = self.yo_i;
        let v_s = _mm256_set1_pd(self.yo_v);
        let w_s = _mm256_set1_pd(smoothstep(dz));

        let xv = unsafe { _mm256_loadu_pd(xs.as_ptr()) };
        let xr = _mm256_add_pd(xv, _mm256_set1_pd(self.xo));
        let xf = _mm256_floor_pd(xr);
        let dx_v = _mm256_sub_pd(xr, xf);

        // Bit-exact quintic smoothstep: t*t*t*(t*(t*6 - 15) + 10) without FMA
        let c6 = _mm256_set1_pd(6.0);
        let c15 = _mm256_set1_pd(15.0);
        let c10 = _mm256_set1_pd(10.0);
        let u_v = _mm256_mul_pd(
            _mm256_mul_pd(_mm256_mul_pd(dx_v, dx_v), dx_v),
            _mm256_add_pd(
                _mm256_mul_pd(dx_v, _mm256_sub_pd(_mm256_mul_pd(dx_v, c6), c15)),
                c10,
            ),
        );

        let mut xf_arr = [0.0f64; 4];
        let mut dx_arr = [0.0f64; 4];
        unsafe {
            _mm256_storeu_pd(xf_arr.as_mut_ptr(), xf);
            _mm256_storeu_pd(dx_arr.as_mut_ptr(), dx_v);
        }

        let mut x00 = [0.0f64; 4];
        let mut x10 = [0.0f64; 4];
        let mut x01 = [0.0f64; 4];
        let mut x11 = [0.0f64; 4];
        let mut y00 = [0.0f64; 4];
        let mut y10 = [0.0f64; 4];
        let mut y01 = [0.0f64; 4];
        let mut y11 = [0.0f64; 4];

        for lane in 0..4 {
            let xi = xf_arr[lane] as i32;
            let dx = dx_arr[lane];
            let a = self.p(xi) as i32;
            let aa = self.p(a + yi) as i32;
            let ab = self.p(a + yi + 1) as i32;
            let b = self.p(xi + 1) as i32;
            let ba = self.p(b + yi) as i32;
            let bb = self.p(b + yi + 1) as i32;

            x00[lane] = grad_dot(self.p(aa + zi), dx, dy_grad, dz);
            x10[lane] = grad_dot(self.p(ba + zi), dx - 1.0, dy_grad, dz);
            x01[lane] = grad_dot(self.p(ab + zi), dx, dy_grad - 1.0, dz);
            x11[lane] = grad_dot(self.p(bb + zi), dx - 1.0, dy_grad - 1.0, dz);

            y00[lane] = grad_dot(self.p(aa + zi + 1), dx, dy_grad, dz - 1.0);
            y10[lane] = grad_dot(self.p(ba + zi + 1), dx - 1.0, dy_grad, dz - 1.0);
            y01[lane] = grad_dot(self.p(ab + zi + 1), dx, dy_grad - 1.0, dz - 1.0);
            y11[lane] = grad_dot(self.p(bb + zi + 1), dx - 1.0, dy_grad - 1.0, dz - 1.0);
        }

        let lerp4 = |t: __m256d, a: __m256d, b: __m256d| {
            _mm256_add_pd(a, _mm256_mul_pd(t, _mm256_sub_pd(b, a)))
        };
        let l0 = lerp4(u_v, unsafe { _mm256_loadu_pd(x00.as_ptr()) }, unsafe {
            _mm256_loadu_pd(x10.as_ptr())
        });
        let l1 = lerp4(u_v, unsafe { _mm256_loadu_pd(x01.as_ptr()) }, unsafe {
            _mm256_loadu_pd(x11.as_ptr())
        });
        let l2 = lerp4(u_v, unsafe { _mm256_loadu_pd(y00.as_ptr()) }, unsafe {
            _mm256_loadu_pd(y10.as_ptr())
        });
        let l3 = lerp4(u_v, unsafe { _mm256_loadu_pd(y01.as_ptr()) }, unsafe {
            _mm256_loadu_pd(y11.as_ptr())
        });

        let m0 = lerp4(v_s, l0, l1);
        let m1 = lerp4(v_s, l2, l3);
        let res = lerp4(w_s, m0, m1);

        let mut out = [0.0f64; 4];
        unsafe { _mm256_storeu_pd(out.as_mut_ptr(), res) };
        out
    }

    #[inline(always)]
    pub fn sample_2d_xz(&self, x: f64, z: f64) -> f64 {
        let xr = x + self.xo;
        let zr = z + self.zo;
        let (xi, dx) = floor_split(xr);
        let (zi, dz) = floor_split(zr);
        let dy_grad = self.yo_dy;
        let yi = self.yo_i;

        let u = smoothstep(dx);
        let v = self.yo_v;
        let w = smoothstep(dz);

        let a = self.p(xi) as i32;
        let aa = self.p(a + yi) as i32;
        let ab = self.p(a + yi + 1) as i32;
        let b = self.p(xi + 1) as i32;
        let ba = self.p(b + yi) as i32;
        let bb = self.p(b + yi + 1) as i32;

        let x00 = grad_dot(self.p(aa + zi), dx, dy_grad, dz);
        let x10 = grad_dot(self.p(ba + zi), dx - 1.0, dy_grad, dz);
        let x01 = grad_dot(self.p(ab + zi), dx, dy_grad - 1.0, dz);
        let x11 = grad_dot(self.p(bb + zi), dx - 1.0, dy_grad - 1.0, dz);

        let y00 = grad_dot(self.p(aa + zi + 1), dx, dy_grad, dz - 1.0);
        let y10 = grad_dot(self.p(ba + zi + 1), dx - 1.0, dy_grad, dz - 1.0);
        let y01 = grad_dot(self.p(ab + zi + 1), dx, dy_grad - 1.0, dz - 1.0);
        let y11 = grad_dot(self.p(bb + zi + 1), dx - 1.0, dy_grad - 1.0, dz - 1.0);

        trilerp(u, v, w, x00, x10, x01, x11, y00, y10, y01, y11)
    }

    #[inline(always)]
    fn prep_xz(&self, x: f64, z: f64) -> OctaveXz {
        let xr = x + self.xo;
        let zr = z + self.zo;
        let (xi, dx) = floor_split(xr);
        let (zi, dz) = floor_split(zr);
        OctaveXz {
            a: self.p(xi) as i32,
            b: self.p(xi + 1) as i32,
            zi,
            dx,
            dz,
            u: smoothstep(dx),
            w: smoothstep(dz),
        }
    }

    #[inline(always)]
    fn sample_prepared_y(
        &self,
        xz: &OctaveXz,
        y: f64,
        y_scale: f64,
        inv_y_scale: f64,
        y_max: f64,
    ) -> f64 {
        let yr = y + self.yo;
        let (yi, dy) = floor_split(yr);
        let dy_grad = if y_scale != 0.0 {
            let f = if y_max >= 0.0 && y_max < dy {
                y_max
            } else {
                dy
            };
            dy - floor_f(f * inv_y_scale + 1.0e-7) * y_scale
        } else {
            dy
        };
        let v = smoothstep(dy);
        let aa = self.p(xz.a + yi) as i32;
        let ab = self.p(xz.a + yi + 1) as i32;
        let ba = self.p(xz.b + yi) as i32;
        let bb = self.p(xz.b + yi + 1) as i32;
        let zi = xz.zi;
        let dx = xz.dx;
        let dz = xz.dz;

        let x00 = grad_dot(self.p(aa + zi), dx, dy_grad, dz);
        let x10 = grad_dot(self.p(ba + zi), dx - 1.0, dy_grad, dz);
        let x01 = grad_dot(self.p(ab + zi), dx, dy_grad - 1.0, dz);
        let x11 = grad_dot(self.p(bb + zi), dx - 1.0, dy_grad - 1.0, dz);

        let y00 = grad_dot(self.p(aa + zi + 1), dx, dy_grad, dz - 1.0);
        let y10 = grad_dot(self.p(ba + zi + 1), dx - 1.0, dy_grad, dz - 1.0);
        let y01 = grad_dot(self.p(ab + zi + 1), dx, dy_grad - 1.0, dz - 1.0);
        let y11 = grad_dot(self.p(bb + zi + 1), dx - 1.0, dy_grad - 1.0, dz - 1.0);

        trilerp(xz.u, v, xz.w, x00, x10, x01, x11, y00, y10, y01, y11)
    }

    /// Vanilla's `ImprovedNoise.noise(x, y, z, yScale, yMax)` supporting Y-smearing for `BlendedNoise`.
    #[inline]
    pub fn sample_with_y(&self, x: f64, y: f64, z: f64, y_scale: f64, y_max: f64) -> f64 {
        self.sample_inner(x, y, z, y_scale, y_max, y_scale != 0.0)
    }

    #[inline(always)]
    fn sample_inner(
        &self,
        x: f64,
        y: f64,
        z: f64,
        y_scale: f64,
        y_max: f64,
        use_smear: bool,
    ) -> f64 {
        let xr = x + self.xo;
        let yr = y + self.yo;
        let zr = z + self.zo;

        let (xi, dx) = floor_split(xr);
        let (yi, dy) = floor_split(yr);
        let (zi, dz) = floor_split(zr);

        let dy_grad = if use_smear {
            let f = if y_max >= 0.0 && y_max < dy {
                y_max
            } else {
                dy
            };
            dy - floor_f(f / y_scale + 1.0e-7) * y_scale
        } else {
            dy
        };

        let u = smoothstep(dx);
        let v = smoothstep(dy);
        let w = smoothstep(dz);

        let a = self.p(xi) as i32;
        let aa = self.p(a + yi) as i32;
        let ab = self.p(a + yi + 1) as i32;
        let b = self.p(xi + 1) as i32;
        let ba = self.p(b + yi) as i32;
        let bb = self.p(b + yi + 1) as i32;

        let x00 = grad_dot(self.p(aa + zi), dx, dy_grad, dz);
        let x10 = grad_dot(self.p(ba + zi), dx - 1.0, dy_grad, dz);
        let x01 = grad_dot(self.p(ab + zi), dx, dy_grad - 1.0, dz);
        let x11 = grad_dot(self.p(bb + zi), dx - 1.0, dy_grad - 1.0, dz);

        let y00 = grad_dot(self.p(aa + zi + 1), dx, dy_grad, dz - 1.0);
        let y10 = grad_dot(self.p(ba + zi + 1), dx - 1.0, dy_grad, dz - 1.0);
        let y01 = grad_dot(self.p(ab + zi + 1), dx, dy_grad - 1.0, dz - 1.0);
        let y11 = grad_dot(self.p(bb + zi + 1), dx - 1.0, dy_grad - 1.0, dz - 1.0);

        trilerp(u, v, w, x00, x10, x01, x11, y00, y10, y01, y11)
    }
}

/// Vanilla's `PerlinNoise` (multi-octave `ImprovedNoise`).
#[derive(Debug, Clone)]
pub struct PerlinNoise {
    octaves: Vec<Option<ImprovedNoise>>,
    amplitudes: Vec<f64>,
    active: Vec<(ImprovedNoise, f64, f64)>,
    lowest_freq_input_factor: f64,
    lowest_freq_value_factor: f64,
}

impl PerlinNoise {
    fn build_active(
        octaves: &[Option<ImprovedNoise>],
        amplitudes: &[f64],
        lowest_freq_input_factor: f64,
        lowest_freq_value_factor: f64,
    ) -> Vec<(ImprovedNoise, f64, f64)> {
        let mut active = Vec::new();
        let mut input_factor = lowest_freq_input_factor;
        let mut value_factor = lowest_freq_value_factor;
        for (octave, &amp) in octaves.iter().zip(amplitudes.iter()) {
            if let Some(noise) = octave {
                active.push((noise.clone(), input_factor, amp * value_factor));
            }
            input_factor *= 2.0;
            value_factor *= 0.5;
        }
        active
    }

    fn rebuild_active(&mut self) {
        self.active = Self::build_active(
            &self.octaves,
            &self.amplitudes,
            self.lowest_freq_input_factor,
            self.lowest_freq_value_factor,
        );
    }

    pub fn new<R: NoiseRandom>(rng: &mut R, first_octave: i32, amplitudes: &[f64]) -> Self {
        let factory = rng.fork_positional_rng();
        let mut octaves = Vec::with_capacity(amplitudes.len());
        for (i, &amp) in amplitudes.iter().enumerate() {
            if amp != 0.0 {
                let octave_idx = first_octave + i as i32;
                let mut oct_rng = factory.hash_of(&format!("octave_{octave_idx}"));
                octaves.push(Some(ImprovedNoise::new(&mut oct_rng)));
            } else {
                octaves.push(None);
            }
        }
        let lowest_freq_input_factor = 2.0_f64.powi(first_octave);
        let lowest_freq_value_factor = 2.0_f64.powi(amplitudes.len() as i32 - 1)
            / (2.0_f64.powi(amplitudes.len() as i32) - 1.0);
        let active = Self::build_active(
            &octaves,
            amplitudes,
            lowest_freq_input_factor,
            lowest_freq_value_factor,
        );
        Self {
            octaves,
            amplitudes: amplitudes.to_vec(),
            active,
            lowest_freq_input_factor,
            lowest_freq_value_factor,
        }
    }

    /// Vanilla's legacy `PerlinNoise` initialization used by `BlendedNoise` (`old_blended_noise`),
    /// which samples `ImprovedNoise` octaves sequentially from highest frequency (`0`) down to `first_octave`.
    pub fn new_legacy_for_blended<R: NoiseRandom>(
        rng: &mut R,
        first_octave: i32,
        count: usize,
    ) -> Self {
        let mut octaves = vec![None; count];
        if count > 0 {
            octaves[count - 1] = Some(ImprovedNoise::new(rng));
            for i in (0..count - 1).rev() {
                octaves[i] = Some(ImprovedNoise::new(rng));
            }
        }
        let lowest_freq_input_factor = 2.0_f64.powi(first_octave);
        let lowest_freq_value_factor =
            2.0_f64.powi(count as i32 - 1) / (2.0_f64.powi(count as i32) - 1.0);
        let amplitudes = vec![1.0; count];
        let active = Self::build_active(
            &octaves,
            &amplitudes,
            lowest_freq_input_factor,
            lowest_freq_value_factor,
        );
        Self {
            octaves,
            amplitudes,
            active,
            lowest_freq_input_factor,
            lowest_freq_value_factor,
        }
    }

    pub fn get_value(&self, x: f64, y: f64, z: f64) -> f64 {
        let mut value = 0.0;
        if y == 0.0 {
            for (noise, input_factor, scale) in &self.active {
                let nx = wrap(x * input_factor);
                let nz = wrap(z * input_factor);
                value += noise.sample_2d_xz(nx, nz) * scale;
            }
        } else {
            for (noise, input_factor, scale) in &self.active {
                let nx = wrap(x * input_factor);
                let ny = wrap(y * input_factor);
                let nz = wrap(z * input_factor);
                value += noise.sample_inner(nx, ny, nz, 0.0, 0.0, false) * scale;
            }
        }
        value
    }

    /// Evaluates 4 X-coordinates at `y = 0.0` and shared `z` simultaneously using AVX2 when available.
    pub fn get_value_2d_4x(&self, xs: [f64; 4], z: f64) -> [f64; 4] {
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            let mut acc = [0.0f64; 4];
            for (noise, input_factor, scale) in &self.active {
                let nxs = [
                    wrap(xs[0] * input_factor),
                    wrap(xs[1] * input_factor),
                    wrap(xs[2] * input_factor),
                    wrap(xs[3] * input_factor),
                ];
                let nz = wrap(z * input_factor);
                // SAFETY: AVX2 support verified once above for all octaves.
                let samples = unsafe { noise.sample_2d_xz_4x_avx2(nxs, nz) };
                for i in 0..4 {
                    acc[i] += samples[i] * scale;
                }
            }
            return acc;
        }
        let mut acc = [0.0f64; 4];
        for (noise, input_factor, scale) in &self.active {
            let nxs = [
                wrap(xs[0] * input_factor),
                wrap(xs[1] * input_factor),
                wrap(xs[2] * input_factor),
                wrap(xs[3] * input_factor),
            ];
            let nz = wrap(z * input_factor);
            let samples = noise.sample_2d_xz_4x(nxs, nz);
            for i in 0..4 {
                acc[i] += samples[i] * scale;
            }
        }
        acc
    }
}

/// `DoublePerlinNoiseSampler`'s second octave stack is sampled at `coordinate * 1.0181268882175227`.
const DOUBLE_PERLIN_OFFSET: f64 = 1.018_126_888_217_522_7;

/// Vanilla's `PerlinNoise.wrap(double)` to keep coordinates within `[-16777216, 16777216]`.
#[inline(always)]
fn wrap(v: f64) -> f64 {
    if v.abs() < 16_777_216.0 {
        v
    } else {
        v - floor_f(v / 33_554_432.0 + 0.5) * 33_554_432.0
    }
}

/// Vanilla's `NormalNoise` (`DoublePerlinNoiseSampler`).
#[derive(Debug, Clone)]
pub struct NormalNoise {
    value_factor: f64,
    first: PerlinNoise,
    second: PerlinNoise,
    /// `NormalNoise.createForLegacyNetherBiome`: the pre-1.18 float stack used by the nether
    /// `temperature` / `vegetation` climate noises.
    legacy: Option<std::sync::Arc<LegacyNetherNoise>>,
}

impl NormalNoise {
    pub fn new<R: NoiseRandom>(rng: &mut R, first_octave: i32, amplitudes: &[f64]) -> Self {
        let first = PerlinNoise::new(rng, first_octave, amplitudes);
        let second = PerlinNoise::new(rng, first_octave, amplitudes);

        let mut min_nonzero = usize::MAX;
        let mut max_nonzero = 0usize;
        for (i, &amp) in amplitudes.iter().enumerate() {
            if amp != 0.0 {
                min_nonzero = min_nonzero.min(i);
                max_nonzero = max_nonzero.max(i);
            }
        }
        let span = if min_nonzero <= max_nonzero {
            (max_nonzero - min_nonzero) as f64
        } else {
            0.0
        };
        let expected_deviation = 0.1 * (1.0 + 1.0 / (span + 1.0));
        let value_factor = (1.0 / 6.0) / expected_deviation;

        Self {
            value_factor,
            first,
            second,
            legacy: None,
        }
    }

    /// The legacy nether-biome noise of `NormalNoise.createForLegacyNetherBiome` for the noise
    /// parameters `(first_octave, octave_count, base_amplitude, amplitude modifiers)`, seeded from
    /// a `LegacyRandomSource(seed)`.
    pub fn legacy_nether_biome(
        seed: u64,
        first_octave: i32,
        octave_count: usize,
        base_amplitude: f64,
        modifiers: &[f64],
    ) -> Self {
        let stack =
            LegacyNetherNoise::new(seed, first_octave, octave_count, base_amplitude, modifiers);
        let mut base = Self::new(
            &mut XoroshiroRandom::from_seed(0),
            first_octave,
            &vec![1.0; octave_count.max(1)],
        );
        base.legacy = Some(std::sync::Arc::new(stack));
        base
    }

    /// Creates a `NormalNoise` matching Minecraft 26.3's `NormalNoise(Parameters)` formula:
    /// octaves have `amp_i = base_amplitude * (2^(n-1)/(2^n-1)) * 0.5^i * mod_i`, and
    /// `normalizationFactor = (sum_amps / 3) / (sqrt(sum((0.2702247831245211 * |amp_i|)^2)) * sqrt(2))`.
    pub fn with_base_amplitude<R: NoiseRandom + Clone>(
        rng: &mut R,
        first_octave: i32,
        amplitudes: &[f64],
        base_amplitude: f64,
    ) -> Self {
        let mut float_rng = rng.clone();
        let mut n = Self::new(rng, first_octave, amplitudes);
        let count = amplitudes.len();
        if count == 0 {
            return n;
        }
        let lfvf = 2.0_f64.powi(count as i32 - 1) / (2.0_f64.powi(count as i32) - 1.0);
        let mut amp_step = base_amplitude * lfvf;
        let mut sum_amps = 0.0_f64;
        let mut sum_sq = 0.0_f64;
        for &m in amplitudes {
            if m != 0.0 {
                let oct_amp = amp_step * m;
                sum_amps += oct_amp;
                let dev = 0.270_224_783_124_521_1 * oct_amp.abs();
                sum_sq += dev * dev;
            }
            amp_step *= 0.5;
        }
        let est_dev = sum_sq.sqrt();
        if est_dev > 0.0 {
            n.first.lowest_freq_value_factor = base_amplitude * lfvf;
            n.second.lowest_freq_value_factor = base_amplitude * lfvf;
            n.first.rebuild_active();
            n.second.rebuild_active();
            n.value_factor = (sum_amps / 3.0) / (est_dev * std::f64::consts::SQRT_2);
            // 26.3 samples `NormalNoise` as an interleaved float `NoiseStack`.
            let first_factory = float_rng.fork_positional_rng();
            let second_factory = float_rng.fork_positional_rng();
            let mut layers = Vec::new();
            let mut frequency = 2.0_f64.powi(first_octave);
            let mut amplitude = base_amplitude * lfvf;
            for (i, &m) in amplitudes.iter().enumerate() {
                if m != 0.0 {
                    let seed = format!("octave_{}", first_octave + i as i32);
                    let factor = (n.value_factor * (amplitude * m)) as f32;
                    let mut a = first_factory.hash_of(&seed);
                    layers.push((FloatPerlinBox(FloatPerlin::new(&mut a)), frequency, factor));
                    let mut b = second_factory.hash_of(&seed);
                    layers.push((
                        FloatPerlinBox(FloatPerlin::new(&mut b)),
                        frequency * 1.018_126_888_217_522_7,
                        factor,
                    ));
                }
                frequency *= 2.0;
                amplitude *= 0.5;
            }
            let avx = AvxArrays::new(&layers);
            n.legacy = Some(std::sync::Arc::new(LegacyNetherNoise { layers, avx }));
        }
        n
    }

    /// `NormalNoise.createParity`: the float noise with the strength the noise of these amplitudes
    /// had before 26.3.
    pub fn parity<R: NoiseRandom + Clone>(
        rng: &mut R,
        first_octave: i32,
        amplitudes: &[f64],
    ) -> Self {
        let strength = |noise: &Self| noise.value_factor * noise.first.lowest_freq_value_factor;
        let wanted = strength(&Self::new(&mut rng.clone(), first_octave, amplitudes));
        let unit = Self::with_base_amplitude(&mut rng.clone(), first_octave, amplitudes, 1.0);
        Self::with_base_amplitude(rng, first_octave, amplitudes, wanted / strength(&unit))
    }

    /// Conservative upper bound on `|get_value(..)|` for any input position.
    ///
    /// Each interleaved `FloatPerlin` output is a trilinear blend of gradients with two `±1`
    /// components; weighting the worst gradient dot per corner by the smooth quintic weights
    /// bounds the absolute value by 1.05. Returns `INFINITY` for the small non-legacy test
    /// fallback where that stack layout does not apply.
    pub fn max_abs_bound(&self) -> f64 {
        let Some(legacy) = &self.legacy else {
            return f64::INFINITY;
        };
        let mut sum = 0.0_f64;
        for (_, _, amplitude) in &legacy.layers {
            sum += f64::from(*amplitude).abs();
        }
        sum * 1.05 + 1e-5
    }

    pub fn get_value(&self, x: f64, y: f64, z: f64) -> f64 {
        if let Some(legacy) = &self.legacy {
            return f64::from(legacy.get(x, y, z));
        }
        let x2 = x * 1.018_126_888_217_522_7;
        let y2 = y * 1.018_126_888_217_522_7;
        let z2 = z * 1.018_126_888_217_522_7;
        (self.first.get_value(x, y, z) + self.second.get_value(x2, y2, z2)) * self.value_factor
    }

    /// Evaluates a slice of `(xs[i], y, zs[i])` positions sharing a single `y` coordinate,
    /// matching [`Self::get_value`] bit-for-bit via batched 8-wide AVX2 `FloatPerlin` evaluation.
    pub fn get_batch_xz(&self, xs: &[f64], y: f64, zs: &[f64], out: &mut [f64]) {
        debug_assert_eq!(xs.len(), zs.len());
        debug_assert_eq!(xs.len(), out.len());
        if let Some(legacy) = &self.legacy {
            let mut acc = [0.0f32; 32];
            for ((x_ch, z_ch), o_ch) in xs.chunks(32).zip(zs.chunks(32)).zip(out.chunks_mut(32)) {
                let len = x_ch.len();
                legacy.get_batch_xz(x_ch, y, z_ch, &mut acc[..len]);
                for i in 0..len {
                    o_ch[i] = f64::from(acc[i]);
                }
            }
            return;
        }
        // Standard double-perlin noise. The 2D case (`y == 0`): every Overworld/End climate
        // channel and the chunk `5x5` corner prewarm sample a row of columns that share a `z`,
        // so those rows run four columns at a time through the AVX2-capable 4-wide kernels.
        // The result is bit-identical to [`Self::get_value`] (see the batch tests below).
        if y == 0.0 {
            let mut start = 0usize;
            while start < xs.len() {
                let z = zs[start];
                let mut end = start + 1;
                while end < xs.len() && zs[end].to_bits() == z.to_bits() {
                    end += 1;
                }
                let mut i = start;
                while i + 4 <= end {
                    let x4 = [xs[i], xs[i + 1], xs[i + 2], xs[i + 3]];
                    let first = self.first.get_value_2d_4x(x4, z);
                    let scaled = [
                        x4[0] * DOUBLE_PERLIN_OFFSET,
                        x4[1] * DOUBLE_PERLIN_OFFSET,
                        x4[2] * DOUBLE_PERLIN_OFFSET,
                        x4[3] * DOUBLE_PERLIN_OFFSET,
                    ];
                    let second = self
                        .second
                        .get_value_2d_4x(scaled, z * DOUBLE_PERLIN_OFFSET);
                    for lane in 0..4 {
                        out[i + lane] = (first[lane] + second[lane]) * self.value_factor;
                    }
                    i += 4;
                }
                for k in i..end {
                    out[k] = self.get_value(xs[k], 0.0, zs[k]);
                }
                start = end;
            }
            return;
        }
        for i in 0..xs.len() {
            out[i] = self.get_value(xs[i], y, zs[i]);
        }
    }
}

/// Vanilla's `BlendedNoise` (`minecraft:old_blended_noise`).
#[derive(Debug, Clone)]
pub struct BlendedNoise {
    float: std::sync::Arc<FloatBlended>,
    min_octs: Box<[ImprovedNoise; 16]>,
    max_octs: Box<[ImprovedNoise; 16]>,
    main_octs: Box<[ImprovedNoise; 8]>,
    xz_multiplier: f64,
    y_multiplier: f64,
    inv_xz_factor: f64,
    inv_y_factor: f64,
    d6: f64,
    d7: f64,
    inv_d6: f64,
    inv_d7: f64,
}

impl BlendedNoise {
    pub fn new<R: NoiseRandom + Clone>(
        rng: &mut R,
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear_scale_multiplier: f64,
    ) -> Self {
        let float = std::sync::Arc::new(FloatBlended::new(
            &mut rng.clone(),
            684.412 * xz_scale,
            684.412 * y_scale,
            xz_factor,
            y_factor,
            smear_scale_multiplier,
        ));
        let min_limit_noise = PerlinNoise::new_legacy_for_blended(rng, -15, 16);
        let max_limit_noise = PerlinNoise::new_legacy_for_blended(rng, -15, 16);
        let main_noise = PerlinNoise::new_legacy_for_blended(rng, -7, 8);
        let min_octs: Box<[ImprovedNoise; 16]> = Box::new(std::array::from_fn(|j| {
            min_limit_noise.octaves[15 - j]
                .clone()
                .expect("blended min octave present")
        }));
        let max_octs: Box<[ImprovedNoise; 16]> = Box::new(std::array::from_fn(|j| {
            max_limit_noise.octaves[15 - j]
                .clone()
                .expect("blended max octave present")
        }));
        let main_octs: Box<[ImprovedNoise; 8]> = Box::new(std::array::from_fn(|j| {
            main_noise.octaves[7 - j]
                .clone()
                .expect("blended main octave present")
        }));
        let xz_multiplier = 684.412 * xz_scale;
        let y_multiplier = 684.412 * y_scale;
        let inv_xz_factor = 1.0 / xz_factor;
        let inv_y_factor = 1.0 / y_factor;
        let d6 = y_multiplier * smear_scale_multiplier;
        let d7 = d6 * inv_y_factor;
        let inv_d6 = if d6 != 0.0 { 1.0 / d6 } else { 0.0 };
        let inv_d7 = if d7 != 0.0 { 1.0 / d7 } else { 0.0 };
        Self {
            float,
            min_octs,
            max_octs,
            main_octs,
            xz_multiplier,
            y_multiplier,
            inv_xz_factor,
            inv_y_factor,
            d6,
            d7,
            inv_d6,
            inv_d7,
        }
    }

    pub fn sample(&self, x: i32, y: i32, z: i32) -> f64 {
        static OLD_BLENDED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*OLD_BLENDED.get_or_init(|| std::env::var_os("FERRITE_OLD_BLENDED").is_some()) {
            return f64::from(self.float.sample(x, y, z));
        }
        struct BlendedColCache {
            ptr: usize,
            x: i32,
            z: i32,
            main: [OctaveXz; 8],
            min_max: [(OctaveXz, OctaveXz); 16],
        }
        thread_local! {
            static COL_CACHE: std::cell::RefCell<BlendedColCache> = const {
                std::cell::RefCell::new(BlendedColCache {
                    ptr: 0,
                    x: i32::MIN,
                    z: i32::MIN,
                    main: [OctaveXz { a: 0, b: 0, zi: 0, dx: 0.0, dz: 0.0, u: 0.0, w: 0.0 }; 8],
                    min_max: [(
                        OctaveXz { a: 0, b: 0, zi: 0, dx: 0.0, dz: 0.0, u: 0.0, w: 0.0 },
                        OctaveXz { a: 0, b: 0, zi: 0, dx: 0.0, dz: 0.0, u: 0.0, w: 0.0 },
                    ); 16],
                })
            };
        }

        let d1 = y as f64 * self.y_multiplier;
        let d4 = d1 * self.inv_y_factor;
        let d6 = self.d6;
        let d7 = self.d7;
        let inv_d6 = self.inv_d6;
        let inv_d7 = self.inv_d7;
        let self_ptr = self as *const Self as usize;

        COL_CACHE.with(|cell| {
            let mut cache = cell.borrow_mut();
            if cache.ptr != self_ptr || cache.x != x || cache.z != z {
                cache.ptr = self_ptr;
                cache.x = x;
                cache.z = z;
                let d0 = x as f64 * self.xz_multiplier;
                let d2 = z as f64 * self.xz_multiplier;
                let d3 = d0 * self.inv_xz_factor;
                let d5 = d2 * self.inv_xz_factor;
                let mut d11 = 1.0;
                for j in 0..8 {
                    cache.main[j] = self.main_octs[j].prep_xz(wrap(d3 * d11), wrap(d5 * d11));
                    d11 *= 0.5;
                }
                let mut d12 = 1.0;
                for j in 0..16 {
                    let d13 = wrap(d0 * d12);
                    let d15 = wrap(d2 * d12);
                    cache.min_max[j] = (
                        self.min_octs[j].prep_xz(d13, d15),
                        self.max_octs[j].prep_xz(d13, d15),
                    );
                    d12 *= 0.5;
                }
            }

            let mut d8 = 0.0;
            let mut d9 = 0.0;
            let mut d10 = 0.0;
            let mut d11 = 1.0;
            let mut inv_d11 = 1.0;

            for j in 0..8 {
                let sample = self.main_octs[j].sample_prepared_y(
                    &cache.main[j],
                    wrap(d4 * d11),
                    d7 * d11,
                    inv_d7 * inv_d11,
                    d4 * d11,
                );
                d10 += sample * inv_d11;
                d11 *= 0.5;
                inv_d11 *= 2.0;
            }

            let d21 = (d10 / 10.0 + 1.0) * 0.5;
            let flag1 = d21 >= 1.0;
            let flag2 = d21 <= 0.0;
            let mut d12 = 1.0;
            let mut inv_d12 = 1.0;

            if flag1 {
                for j in 0..16 {
                    let d14 = wrap(d1 * d12);
                    d9 += self.max_octs[j].sample_prepared_y(
                        &cache.min_max[j].1,
                        d14,
                        d6 * d12,
                        inv_d6 * inv_d12,
                        d14,
                    ) * inv_d12;
                    d12 *= 0.5;
                    inv_d12 *= 2.0;
                }
            } else if flag2 {
                for j in 0..16 {
                    let d14 = wrap(d1 * d12);
                    d8 += self.min_octs[j].sample_prepared_y(
                        &cache.min_max[j].0,
                        d14,
                        d6 * d12,
                        inv_d6 * inv_d12,
                        d14,
                    ) * inv_d12;
                    d12 *= 0.5;
                    inv_d12 *= 2.0;
                }
            } else {
                for j in 0..16 {
                    let d14 = wrap(d1 * d12);
                    let ys = d6 * d12;
                    let inv_ys = inv_d6 * inv_d12;
                    let (ref min_xz, ref max_xz) = cache.min_max[j];
                    d8 +=
                        self.min_octs[j].sample_prepared_y(min_xz, d14, ys, inv_ys, d14) * inv_d12;
                    d9 +=
                        self.max_octs[j].sample_prepared_y(max_xz, d14, ys, inv_ys, d14) * inv_d12;
                    d12 *= 0.5;
                    inv_d12 *= 2.0;
                }
            }

            let clamped = lerp(d21.clamp(0.0, 1.0), d8 / 512.0, d9 / 512.0);
            clamped / 128.0
        })
    }
}

/// 26.3's float `BlendedNoise` (`old_blended_noise`): three smeared fBm stacks.
struct FloatBlended {
    min: Vec<FloatPerlin>,
    max: Vec<FloatPerlin>,
    main: Vec<FloatPerlin>,
    limit_smear: f64,
    main_smear: f64,
    xz_mult: f64,
    y_mult: f64,
    xz_main: f64,
    y_main: f64,
}

impl std::fmt::Debug for FloatBlended {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FloatBlended")
    }
}

#[cfg(target_arch = "x86_64")]
type XzBlocks<'a> = (
    &'a [[i32; 8]],
    &'a [[i32; 8]],
    &'a [[f32; 8]],
    &'a [[f32; 8]],
);

impl FloatBlended {
    fn new<R: NoiseRandom>(
        rng: &mut R,
        xz_mult: f64,
        y_mult: f64,
        xz_factor: f64,
        y_factor: f64,
        smear: f64,
    ) -> Self {
        let limit_smear = y_mult * smear;
        let main_smear = limit_smear / y_factor;
        let mut build = |octaves: usize| -> Vec<FloatPerlin> {
            (0..octaves).map(|_| FloatPerlin::new(rng)).collect()
        };
        let min = build(16);
        let max = build(16);
        let main = build(8);
        Self {
            min,
            max,
            main,
            limit_smear,
            main_smear,
            xz_mult,
            y_mult,
            xz_main: xz_mult / xz_factor,
            y_main: y_mult / y_factor,
        }
    }

    fn stack(layers: &[FloatPerlin], smear: f64, value_factor: f64, x: f64, y: f64, z: f64) -> f32 {
        #[cfg(target_arch = "x86_64")]
        if layers.len() >= 8 && std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 support verified at runtime above.
            return unsafe { Self::stack_avx2(layers, smear, value_factor, x, y, z) };
        }
        let octaves = layers.len();
        let mut factor = 1.0f64;
        let mut vf = value_factor / (2.0f64.powi(octaves as i32) - 1.0);
        let mut value = 0.0f32;
        for layer in layers {
            value +=
                (vf as f32) * layer.get_smeared(x * factor, y * factor, z * factor, smear * factor);
            factor /= 2.0;
            vf *= 2.0;
        }
        value
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn stack_avx2(
        layers: &[FloatPerlin],
        smear: f64,
        value_factor: f64,
        x: f64,
        y: f64,
        z: f64,
    ) -> f32 {
        let octaves = layers.len();
        let mut factor = 1.0f64;
        let mut vf = value_factor / (2.0f64.powi(octaves as i32) - 1.0);
        let mut value = 0.0f32;
        let mut idx = 0usize;
        while idx + 8 <= octaves {
            let mut fx = [0i32; 8];
            let mut fy = [0i32; 8];
            let mut fz = [0i32; 8];
            let mut rx = [0.0f32; 8];
            let mut ry_smeared = [0.0f32; 8];
            let mut rz = [0.0f32; 8];
            let mut orig_ry = [0.0f32; 8];
            let mut vfs = [0.0f32; 8];
            let mut ptrs = [&layers[idx]; 8];
            for lane in 0..8 {
                let layer = &layers[idx + lane];
                ptrs[lane] = layer;
                let xi = x * factor;
                let yi = y * factor;
                let zi = z * factor;
                let fudge_y_scale = smear * factor;
                let wx = FloatPerlin::wrap(xi) + layer.offset[0];
                let wy = FloatPerlin::wrap(yi) + layer.offset[1];
                let wz = FloatPerlin::wrap(zi) + layer.offset[2];
                let fx_f = floor_f(wx);
                let fy_f = floor_f(wy);
                let fz_f = floor_f(wz);
                fx[lane] = fx_f as i32;
                fy[lane] = fy_f as i32;
                fz[lane] = fz_f as i32;
                let ry64 = wy - fy_f;
                rx[lane] = (wx - fx_f) as f32;
                rz[lane] = (wz - fz_f) as f32;
                let limit = if yi >= 0.0 && yi < ry64 { yi } else { ry64 };
                let fudge = (limit / fudge_y_scale + f64::from(1.0e-7f32)).floor() * fudge_y_scale;
                ry_smeared[lane] = (ry64 - fudge) as f32;
                orig_ry[lane] = ry64 as f32;
                vfs[lane] = vf as f32;
                factor *= 0.5;
                vf *= 2.0;
            }
            let vals = unsafe {
                FloatPerlin::sample_and_lerp_nx_avx2::<8, true>(
                    &ptrs,
                    &fx,
                    &fy,
                    &fz,
                    &rx,
                    &ry_smeared,
                    &rz,
                    &orig_ry,
                )
            };
            for lane in 0..8 {
                value += vfs[lane] * vals[lane];
            }
            idx += 8;
        }
        while idx < octaves {
            value += (vf as f32)
                * layers[idx].get_smeared(x * factor, y * factor, z * factor, smear * factor);
            factor *= 0.5;
            vf *= 2.0;
            idx += 1;
        }
        value
    }

    #[cfg(target_arch = "x86_64")]
    fn prep_xz_block(
        layers: &[FloatPerlin],
        x: f64,
        z: f64,
        factor: &mut f64,
    ) -> ([i32; 8], [i32; 8], [f32; 8], [f32; 8]) {
        let mut fx = [0i32; 8];
        let mut fz = [0i32; 8];
        let mut rx = [0.0f32; 8];
        let mut rz = [0.0f32; 8];
        for lane in 0..8 {
            let layer = &layers[lane];
            let wx = FloatPerlin::wrap(x * *factor) + layer.offset[0];
            let wz = FloatPerlin::wrap(z * *factor) + layer.offset[2];
            let fx_f = floor_f(wx);
            let fz_f = floor_f(wz);
            fx[lane] = fx_f as i32;
            fz[lane] = fz_f as i32;
            rx[lane] = (wx - fx_f) as f32;
            rz[lane] = (wz - fz_f) as f32;
            *factor *= 0.5;
        }
        (fx, fz, rx, rz)
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn stack_avx2_with_xz(
        layers: &[FloatPerlin],
        smear: f64,
        value_factor: f64,
        y: f64,
        xz: XzBlocks<'_>,
    ) -> f32 {
        let (fx_blocks, fz_blocks, rx_blocks, rz_blocks) = xz;
        let octaves = layers.len();
        let mut factor = 1.0f64;
        let mut vf = value_factor / (2.0f64.powi(octaves as i32) - 1.0);
        let mut value = 0.0f32;
        for (bi, chunk) in layers.as_chunks::<8>().0.iter().enumerate() {
            let mut fy = [0i32; 8];
            let mut ry_smeared = [0.0f32; 8];
            let mut orig_ry = [0.0f32; 8];
            let mut vfs = [0.0f32; 8];
            let ptrs = [
                &chunk[0], &chunk[1], &chunk[2], &chunk[3], &chunk[4], &chunk[5], &chunk[6],
                &chunk[7],
            ];
            let mut offsets = [0.0f64; 8];
            let mut factors = [0.0f64; 8];
            for lane in 0..8 {
                offsets[lane] = ptrs[lane].offset[1];
                factors[lane] = factor;
                vfs[lane] = vf as f32;
                factor *= 0.5;
                vf *= 2.0;
            }
            {
                use core::arch::x86_64::*;
                let y_v = _mm256_set1_pd(y);
                let smear_v = _mm256_set1_pd(smear);
                let eps_v = _mm256_set1_pd(f64::from(1.0e-7f32));
                let zero = _mm256_setzero_pd();
                for group in 0..2 {
                    let off = group * 4;
                    let f4 = unsafe { _mm256_loadu_pd(factors.as_ptr().add(off)) };
                    let yi = _mm256_mul_pd(y_v, f4);
                    let fudge_scale = _mm256_mul_pd(smear_v, f4);
                    let vy = unsafe { wrap4_avx2(yi) };
                    let wy =
                        _mm256_add_pd(vy, unsafe { _mm256_loadu_pd(offsets.as_ptr().add(off)) });
                    let (floor_i, floor_f) = unsafe { floor4_parts_avx2(wy) };
                    let ry64 = _mm256_sub_pd(wy, floor_f);
                    let ge_zero = _mm256_cmp_pd::<_CMP_GE_OQ>(yi, zero);
                    let below_ry = _mm256_cmp_pd::<_CMP_LT_OQ>(yi, ry64);
                    let mask = _mm256_and_pd(ge_zero, below_ry);
                    let limit = _mm256_blendv_pd(ry64, yi, mask);
                    let quot = _mm256_div_pd(limit, fudge_scale);
                    let floored = _mm256_floor_pd(_mm256_add_pd(quot, eps_v));
                    let fudge = _mm256_mul_pd(floored, fudge_scale);
                    let smeared = _mm256_sub_pd(ry64, fudge);
                    unsafe {
                        _mm_storeu_si128(fy.as_mut_ptr().add(off) as *mut __m128i, floor_i);
                        _mm_storeu_ps(ry_smeared.as_mut_ptr().add(off), _mm256_cvtpd_ps(smeared));
                        _mm_storeu_ps(orig_ry.as_mut_ptr().add(off), _mm256_cvtpd_ps(ry64));
                    }
                }
            }
            let vals = unsafe {
                FloatPerlin::sample_and_lerp_nx_avx2::<8, true>(
                    &ptrs,
                    &fx_blocks[bi],
                    &fy,
                    &fz_blocks[bi],
                    &rx_blocks[bi],
                    &ry_smeared,
                    &rz_blocks[bi],
                    &orig_ry,
                )
            };
            for lane in 0..8 {
                value += vfs[lane] * vals[lane];
            }
        }
        value
    }

    fn sample(&self, bx: i32, by: i32, bz: i32) -> f32 {
        #[cfg(target_arch = "x86_64")]
        if self.main.len() == 8
            && self.min.len() == 16
            && self.max.len() == 16
            && std::arch::is_x86_feature_detected!("avx2")
        {
            #[derive(Clone, Copy)]
            struct FloatColCache {
                ptr: usize,
                bx: i32,
                bz: i32,
                main_fx: [[i32; 8]; 1],
                main_fz: [[i32; 8]; 1],
                main_rx: [[f32; 8]; 1],
                main_rz: [[f32; 8]; 1],
                min_fx: [[i32; 8]; 2],
                min_fz: [[i32; 8]; 2],
                min_rx: [[f32; 8]; 2],
                min_rz: [[f32; 8]; 2],
                max_fx: [[i32; 8]; 2],
                max_fz: [[i32; 8]; 2],
                max_rx: [[f32; 8]; 2],
                max_rz: [[f32; 8]; 2],
            }
            thread_local! {
                static FLOAT_COL_CACHE: std::cell::RefCell<FloatColCache> = const {
                    std::cell::RefCell::new(FloatColCache {
                        ptr: 0,
                        bx: i32::MIN,
                        bz: i32::MIN,
                        main_fx: [[0; 8]; 1],
                        main_fz: [[0; 8]; 1],
                        main_rx: [[0.0; 8]; 1],
                        main_rz: [[0.0; 8]; 1],
                        min_fx: [[0; 8]; 2],
                        min_fz: [[0; 8]; 2],
                        min_rx: [[0.0; 8]; 2],
                        min_rz: [[0.0; 8]; 2],
                        max_fx: [[0; 8]; 2],
                        max_fz: [[0; 8]; 2],
                        max_rx: [[0.0; 8]; 2],
                        max_rz: [[0.0; 8]; 2],
                    })
                };
            }
            let self_ptr = self as *const Self as usize;
            let y = f64::from(by);
            return FLOAT_COL_CACHE.with(|cell| {
                let mut cache = cell.borrow_mut();
                if cache.ptr != self_ptr || cache.bx != bx || cache.bz != bz {
                    cache.ptr = self_ptr;
                    cache.bx = bx;
                    cache.bz = bz;
                    let (x, z) = (f64::from(bx), f64::from(bz));
                    let mut f_main = 1.0f64;
                    let (fx0, fz0, rx0, rz0) = Self::prep_xz_block(
                        &self.main,
                        x * self.xz_main,
                        z * self.xz_main,
                        &mut f_main,
                    );
                    cache.main_fx[0] = fx0;
                    cache.main_fz[0] = fz0;
                    cache.main_rx[0] = rx0;
                    cache.main_rz[0] = rz0;

                    let (lx, lz) = (x * self.xz_mult, z * self.xz_mult);
                    let mut f_min = 1.0f64;
                    let (fx0, fz0, rx0, rz0) =
                        Self::prep_xz_block(&self.min[..8], lx, lz, &mut f_min);
                    let (fx1, fz1, rx1, rz1) =
                        Self::prep_xz_block(&self.min[8..16], lx, lz, &mut f_min);
                    cache.min_fx = [fx0, fx1];
                    cache.min_fz = [fz0, fz1];
                    cache.min_rx = [rx0, rx1];
                    cache.min_rz = [rz0, rz1];

                    let mut f_max = 1.0f64;
                    let (fx0, fz0, rx0, rz0) =
                        Self::prep_xz_block(&self.max[..8], lx, lz, &mut f_max);
                    let (fx1, fz1, rx1, rz1) =
                        Self::prep_xz_block(&self.max[8..16], lx, lz, &mut f_max);
                    cache.max_fx = [fx0, fx1];
                    cache.max_fz = [fz0, fz1];
                    cache.max_rx = [rx0, rx1];
                    cache.max_rz = [rz0, rz1];
                }
                // SAFETY: AVX2 support verified above.
                let main = unsafe {
                    Self::stack_avx2_with_xz(
                        &self.main,
                        self.main_smear,
                        12.75,
                        y * self.y_main,
                        (
                            &cache.main_fx,
                            &cache.main_fz,
                            &cache.main_rx,
                            &cache.main_rz,
                        ),
                    )
                };
                let alpha = (main + 0.5f32).clamp(0.0, 1.0);
                let y_lim = y * self.y_mult;
                let vf_lim = f64::from(0.999_984_74_f32);
                if alpha == 0.0 {
                    unsafe {
                        Self::stack_avx2_with_xz(
                            &self.min,
                            self.limit_smear,
                            vf_lim,
                            y_lim,
                            (&cache.min_fx, &cache.min_fz, &cache.min_rx, &cache.min_rz),
                        )
                    }
                } else if alpha == 1.0 {
                    unsafe {
                        Self::stack_avx2_with_xz(
                            &self.max,
                            self.limit_smear,
                            vf_lim,
                            y_lim,
                            (&cache.max_fx, &cache.max_fz, &cache.max_rx, &cache.max_rz),
                        )
                    }
                } else {
                    let a = unsafe {
                        Self::stack_avx2_with_xz(
                            &self.min,
                            self.limit_smear,
                            vf_lim,
                            y_lim,
                            (&cache.min_fx, &cache.min_fz, &cache.min_rx, &cache.min_rz),
                        )
                    };
                    let b = unsafe {
                        Self::stack_avx2_with_xz(
                            &self.max,
                            self.limit_smear,
                            vf_lim,
                            y_lim,
                            (&cache.max_fx, &cache.max_fz, &cache.max_rx, &cache.max_rz),
                        )
                    };
                    a + alpha * (b - a)
                }
            });
        }
        let (x, y, z) = (f64::from(bx), f64::from(by), f64::from(bz));
        let main = Self::stack(
            &self.main,
            self.main_smear,
            12.75,
            x * self.xz_main,
            y * self.y_main,
            z * self.xz_main,
        );
        let alpha = (main + 0.5f32).clamp(0.0, 1.0);
        let limit = |layers: &[FloatPerlin]| {
            Self::stack(
                layers,
                self.limit_smear,
                f64::from(0.999_984_74_f32),
                x * self.xz_mult,
                y * self.y_mult,
                z * self.xz_mult,
            )
        };
        if alpha == 0.0 {
            limit(&self.min)
        } else if alpha == 1.0 {
            limit(&self.max)
        } else {
            let a = limit(&self.min);
            let b = limit(&self.max);
            a + alpha * (b - a)
        }
    }
}

/// Vanilla 2D `SimplexNoise` used by End outer island generation (`EndIslandDensityFunction`).
#[derive(Debug, Clone)]
pub struct SimplexNoise {
    p: [u8; 256],
}

impl SimplexNoise {
    pub fn new<R: NoiseRandom>(rng: &mut R) -> Self {
        let _xo = rng.next_double();
        let _yo = rng.next_double();
        let _zo = rng.next_double();
        let mut p = [0u8; 256];
        for (i, slot) in p.iter_mut().enumerate() {
            *slot = i as u8;
        }
        for i in 0..256 {
            let j = rng.next_int_bound((256 - i) as i32) as usize + i;
            p.swap(i, j);
        }
        Self { p }
    }

    #[inline]
    fn p(&self, i: i32) -> i32 {
        self.p[(i & 255) as usize] as i32
    }

    fn corner_noise(&self, g: i32, x: f64, y: f64) -> f64 {
        let t = 0.5 - x * x - y * y;
        if t < 0.0 {
            0.0
        } else {
            let t2 = t * t;
            t2 * t2 * grad_dot(g as u8, x, y, 0.0)
        }
    }

    pub fn sample_2d(&self, xin: f64, yin: f64) -> f64 {
        const F2: f64 = 0.366_025_403_784_438_6;
        const G2: f64 = 0.211_324_865_405_187_13;

        let s = (xin + yin) * F2;
        let i = floor_i(xin + s);
        let j = floor_i(yin + s);
        let t = (i + j) as f64 * G2;
        let x0 = xin - (i as f64 - t);
        let y0 = yin - (j as f64 - t);

        let (i1, j1) = if x0 > y0 { (1, 0) } else { (0, 1) };
        let x1 = x0 - i1 as f64 + G2;
        let y1 = y0 - j1 as f64 + G2;
        let x2 = x0 - 1.0 + 2.0 * G2;
        let y2 = y0 - 1.0 + 2.0 * G2;

        let gi0 = self.p(i + self.p(j)) % 12;
        let gi1 = self.p(i + i1 + self.p(j + j1)) % 12;
        let gi2 = self.p(i + 1 + self.p(j + 1)) % 12;

        let n0 = self.corner_noise(gi0, x0, y0);
        let n1 = self.corner_noise(gi1, x1, y1);
        let n2 = self.corner_noise(gi2, x2, y2);
        // `SimplexNoise.get` returns a `float`.
        f64::from((70.0 * (n0 + n1 + n2)) as f32)
    }

    /// 26.3 `EndIslandFunction`: the outer islands' density in `[-0.84375, 0.5625]`, evaluated in
    /// `f32` over 8-block sections (`blockX / 8` truncates toward zero, as Java's does).
    pub fn end_island_density(&self, block_x: i32, block_z: i32) -> f64 {
        thread_local! {
            static ISLAND_CACHE: std::cell::RefCell<Vec<(usize, i64, i64, bool)>> =
                std::cell::RefCell::new(vec![(0, i64::MIN, i64::MIN, false); 4096]);
        }
        let section_x = block_x / 8;
        let section_z = block_z / 8;
        let chunk_x = i64::from(section_x / 2);
        let chunk_z = i64::from(section_z / 2);
        let sub_x = section_x % 2;
        let sub_z = section_z % 2;
        let mut doffs = -100.0_f32;
        let self_ptr = self as *const Self as usize;
        ISLAND_CACHE.with(|cell| {
            let mut cache = cell.borrow_mut();
            for xo in -12_i64..=12 {
                for zo in -12_i64..=12 {
                    let tx = chunk_x + xo;
                    let tz = chunk_z + zo;
                    if tx * tx + tz * tz <= 4096 {
                        continue;
                    }
                    let slot = (((tx as usize) & 63) << 6) | ((tz as usize) & 63);
                    let is_island = {
                        let (p, sx, sz, val) = cache[slot];
                        if p == self_ptr && sx == tx && sz == tz {
                            val
                        } else {
                            // `< -0.9F`: the float constant widened to double.
                            let v = self.sample_2d(tx as f64, tz as f64) < f64::from(-0.9_f32);
                            cache[slot] = (self_ptr, tx, tz, v);
                            v
                        }
                    };
                    if is_island {
                        let size =
                            (tx.abs() as f32 * 3439.0 + tz.abs() as f32 * 147.0) % 13.0 + 9.0;
                        let xd = (sub_x - (xo as i32) * 2) as f32;
                        let zd = (sub_z - (zo as i32) * 2) as f32;
                        let new =
                            (100.0_f32 - (xd * xd + zd * zd).sqrt() * size).clamp(-100.0, 80.0);
                        doffs = doffs.max(new);
                    }
                }
            }
        });
        f64::from((doffs - 8.0_f32) / 128.0_f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parity noise has other octaves than the plain one, but the same strength.
    #[test]
    fn parity_noise_is_as_strong_as_the_old_one() {
        let rng = || crate::random::XoroshiroRandom::from_seed(5);
        for amplitudes in [&[1.0][..], &[1.0, 1.0, 1.0]] {
            let old = NormalNoise::new(&mut rng(), -4, amplitudes);
            let new = NormalNoise::parity(&mut rng(), -4, amplitudes);
            let strength =
                |noise: &NormalNoise| noise.value_factor * noise.first.lowest_freq_value_factor;
            assert!((strength(&old) - strength(&new)).abs() < 1e-12);
            let peak = |noise: &NormalNoise| {
                (0..2000)
                    .map(|i| noise.get_value(f64::from(i) * 7.3, 0.0, 0.0).abs())
                    .fold(0.0, f64::max)
            };
            assert!((0.5..2.0).contains(&(peak(&old) / peak(&new))));
        }
    }

    #[test]
    fn normal_noise_is_bounded_and_deterministic() {
        let mut rng1 = XoroshiroRandom::from_seed(42);
        let mut rng2 = XoroshiroRandom::from_seed(42);
        let n1 = NormalNoise::new(&mut rng1, -7, &[1.0, 1.0, 0.5]);
        let n2 = NormalNoise::new(&mut rng2, -7, &[1.0, 1.0, 0.5]);
        for i in 0..10 {
            let v1 = n1.get_value(i as f64 * 13.5, 64.0, i as f64 * -7.25);
            let v2 = n2.get_value(i as f64 * 13.5, 64.0, i as f64 * -7.25);
            assert_eq!(v1, v2);
            assert!(v1.abs() < 2.5, "unexpectedly large noise value: {v1}");
        }
    }
}

#[cfg(test)]
mod grad_dot_tests {
    use super::*;

    const TABLE: [[f64; 3]; 16] = [
        [1.0, 1.0, 0.0],
        [-1.0, 1.0, 0.0],
        [1.0, -1.0, 0.0],
        [-1.0, -1.0, 0.0],
        [1.0, 0.0, 1.0],
        [-1.0, 0.0, 1.0],
        [1.0, 0.0, -1.0],
        [-1.0, 0.0, -1.0],
        [0.0, 1.0, 1.0],
        [0.0, -1.0, 1.0],
        [0.0, 1.0, -1.0],
        [0.0, -1.0, -1.0],
        [1.0, 1.0, 0.0],
        [0.0, -1.0, 1.0],
        [-1.0, 1.0, 0.0],
        [0.0, -1.0, -1.0],
    ];

    #[test]
    fn multiply_free_gradient_matches_the_lookup_table() {
        for hash in 0..=255u8 {
            let g = TABLE[(hash & 15) as usize];
            let (x, y, z) = (0.37, -1.25, 0.8125);
            assert_eq!(
                grad_dot(hash, x, y, z),
                g[0] * x + g[1] * y + g[2] * z,
                "hash {hash}"
            );
        }
    }
}

#[cfg(test)]
mod wide_sample_tests {
    use super::*;

    #[test]
    fn four_wide_2d_sampling_is_bit_identical_to_scalar_calls() {
        let noise = ImprovedNoise::new(&mut crate::random::XoroshiroRandom::from_seed(0xFE55));
        for step in 0..200 {
            let base = f64::from(step) * 7.31 - 700.0;
            let xs = [base, base + 0.37, base - 12.9, base + 1.0e4];
            let z = f64::from(step) * 3.17 - 100.0;
            let wide = noise.sample_2d_xz_4x(xs, z);
            for lane in 0..4 {
                assert_eq!(
                    wide[lane].to_bits(),
                    noise.sample_2d_xz(xs[lane], z).to_bits(),
                    "step {step} lane {lane}"
                );
            }
        }
    }
}

/// Perlin's 16 gradient vectors. Stored as floats: every value is exactly -1, 0 or 1, so
/// `FloatPerlin::grad_dot` skips an integer-to-float conversion per axis on the hottest path in
/// worldgen.
const GRADIENTS: [[f32; 4]; 16] = [
    [1.0, 1.0, 0.0, 0.0],
    [-1.0, 1.0, 0.0, 0.0],
    [1.0, -1.0, 0.0, 0.0],
    [-1.0, -1.0, 0.0, 0.0],
    [1.0, 0.0, 1.0, 0.0],
    [-1.0, 0.0, 1.0, 0.0],
    [1.0, 0.0, -1.0, 0.0],
    [-1.0, 0.0, -1.0, 0.0],
    [0.0, 1.0, 1.0, 0.0],
    [0.0, -1.0, 1.0, 0.0],
    [0.0, 1.0, -1.0, 0.0],
    [0.0, -1.0, -1.0, 0.0],
    [1.0, 1.0, 0.0, 0.0],
    [0.0, -1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0, 0.0],
    [0.0, -1.0, -1.0, 0.0],
];

/// Duplicate each component table in both 128-bit halves for vpshufb.
/// The byte packs the sign and the seven set exponent bits of +/-1.
#[cfg(target_arch = "x86_64")]
const fn gradient_bytes(axis: usize) -> [u8; 32] {
    let mut out = [0; 32];
    let mut i = 0;
    while i < 32 {
        let v = GRADIENTS[i & 15][axis];
        out[i] = if v < 0.0 {
            0xff
        } else if v > 0.0 {
            0x7f
        } else {
            0
        };
        i += 1;
    }
    out
}

#[cfg(target_arch = "x86_64")]
const GRAD_X: [u8; 32] = gradient_bytes(0);
#[cfg(target_arch = "x86_64")]
const GRAD_Y: [u8; 32] = gradient_bytes(1);
#[cfg(target_arch = "x86_64")]
const GRAD_Z: [u8; 32] = gradient_bytes(2);

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn grad_dot8_avx2(
    hash: core::arch::x86_64::__m256i,
    rx: core::arch::x86_64::__m256,
    ry: core::arch::x86_64::__m256,
    rz: core::arch::x86_64::__m256,
    tx: core::arch::x86_64::__m256i,
    ty: core::arch::x86_64::__m256i,
    tz: core::arch::x86_64::__m256i,
) -> core::arch::x86_64::__m256 {
    use core::arch::x86_64::*;
    // Lookup in the high byte of each lane. Arithmetic shift duplicates
    // the sign and puts the exponent at bit 23. Clear bit 30 and discard
    // the low bytes, leaving exactly 0, 0x3f800000 or 0xbf800000.
    let idx = _mm256_slli_epi32::<24>(_mm256_and_si256(hash, _mm256_set1_epi32(15)));
    let component = |table| {
        let bits = _mm256_srai_epi32::<1>(_mm256_shuffle_epi8(table, idx));
        _mm256_castsi256_ps(_mm256_and_si256(
            bits,
            _mm256_set1_epi32((-1.0f32).to_bits() as i32),
        ))
    };
    let (gx, gy, gz) = (component(tx), component(ty), component(tz));
    _mm256_add_ps(
        _mm256_add_ps(_mm256_mul_ps(gx, rx), _mm256_mul_ps(gy, ry)),
        _mm256_mul_ps(gz, rz),
    )
}

/// 26.3's `PerlinNoise`: float arithmetic around a double random origin.
struct FloatPerlin {
    /// Permutation table duplicated to 512 bytes so the 8-lane hash loop can add a masked
    /// coordinate (0..255) to a permutation value without masking every lookup again.
    perms: [u8; 512],
    offset: [f64; 3],
}

impl FloatPerlin {
    fn new<R: NoiseRandom>(random: &mut R) -> Self {
        let offset = [
            random.next_double() * 256.0,
            random.next_double() * 256.0,
            random.next_double() * 256.0,
        ];
        let mut perms = [0u8; 512];
        for (i, slot) in perms[..256].iter_mut().enumerate() {
            *slot = i as u8;
        }
        for i in 0..256usize {
            let at = random.next_int_bound((256 - i) as i32) as usize;
            perms.swap(i, at + i);
        }
        for i in 0..256usize {
            perms[256 + i] = perms[i];
        }
        Self { perms, offset }
    }

    #[inline(always)]
    fn permute(&self, x: i32) -> i32 {
        // SAFETY: the masked index is in `0..=255`, inside the 512-byte table.
        i32::from(unsafe { *self.perms.get_unchecked((x & 0xFF) as usize) })
    }

    /// Permutation lookup for the 8-lane hash loop, where indices stay in `0..=511`.
    #[inline(always)]
    fn perm_ext(&self, idx: usize) -> u8 {
        // SAFETY: callers only pass indices up to 511 into the duplicated 512-byte table.
        unsafe { *self.perms.get_unchecked(idx) }
    }

    /// Two adjacent permutation lookups in one unaligned `u16` load.
    #[inline(always)]
    fn perm_pair(&self, idx: usize) -> (u8, u8) {
        // SAFETY: callers only pass `idx <= 510`; `idx` and `idx + 1` are inside the 512-byte
        // duplicated table. x86-64 is little-endian, so the low byte is `perms[idx]`.
        let v = unsafe { self.perms.as_ptr().add(idx).cast::<u16>().read_unaligned() };
        (v as u8, (v >> 8) as u8)
    }

    #[inline(always)]
    fn wrap(x: f64) -> f64 {
        let half = f64::from_bits(16_777_216.0f64.to_bits() - 1);
        if x >= -half && x < half {
            x
        } else {
            x - floor_f(x / 33_554_432.0 + 0.5) * 33_554_432.0
        }
    }

    #[inline(always)]
    fn grad_dot(hash: i32, x: f32, y: f32, z: f32) -> f32 {
        let g = GRADIENTS[(hash & 15) as usize];
        g[0] * x + g[1] * y + g[2] * z
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    #[inline]
    #[allow(clippy::too_many_arguments)]
    unsafe fn sample_and_lerp_nx_avx2<const LANES: usize, const SMEARED: bool>(
        layers: &[&FloatPerlin; 8],
        fx: &[i32],
        fy: &[i32],
        fz: &[i32],
        rx: &[f32],
        ry: &[f32],
        rz: &[f32],
        orig_ry: &[f32],
    ) -> [f32; 8] {
        use core::arch::x86_64::*;

        let mut h000 = [0i32; 8];
        let mut h100 = [0i32; 8];
        let mut h010 = [0i32; 8];
        let mut h110 = [0i32; 8];
        let mut h001 = [0i32; 8];
        let mut h101 = [0i32; 8];
        let mut h011 = [0i32; 8];
        let mut h111 = [0i32; 8];

        for lane in 0..LANES {
            // SAFETY: lane is in 0..LANES and every input has at least 8 elements.
            let (p, lfx, lfy, lfz) = unsafe {
                (
                    *layers.get_unchecked(lane),
                    (*fx.get_unchecked(lane) & 255) as usize,
                    (*fy.get_unchecked(lane) & 255) as usize,
                    (*fz.get_unchecked(lane) & 255) as usize,
                )
            };
            let xpair = p.perm_pair(lfx);
            let (x0, x1) = (usize::from(xpair.0), usize::from(xpair.1));
            let p0 = p.perm_pair(x0 + lfy);
            let p1 = p.perm_pair(x1 + lfy);
            let (xy00, xy01) = (usize::from(p0.0), usize::from(p0.1));
            let (xy10, xy11) = (usize::from(p1.0), usize::from(p1.1));
            let z00 = p.perm_pair(xy00 + lfz);
            let z10 = p.perm_pair(xy10 + lfz);
            let z01 = p.perm_pair(xy01 + lfz);
            let z11 = p.perm_pair(xy11 + lfz);
            unsafe {
                *h000.get_unchecked_mut(lane) = i32::from(z00.0);
                *h001.get_unchecked_mut(lane) = i32::from(z00.1);
                *h100.get_unchecked_mut(lane) = i32::from(z10.0);
                *h101.get_unchecked_mut(lane) = i32::from(z10.1);
                *h010.get_unchecked_mut(lane) = i32::from(z01.0);
                *h011.get_unchecked_mut(lane) = i32::from(z01.1);
                *h110.get_unchecked_mut(lane) = i32::from(z11.0);
                *h111.get_unchecked_mut(lane) = i32::from(z11.1);
            }
        }

        let c6 = _mm256_set1_ps(6.0);
        let c15 = _mm256_set1_ps(15.0);
        let c10 = _mm256_set1_ps(10.0);
        let smooth8 = |t: __m256| -> __m256 {
            let t2 = _mm256_mul_ps(t, t);
            let t3 = _mm256_mul_ps(t2, t);
            let inner = _mm256_add_ps(
                _mm256_mul_ps(t, _mm256_sub_ps(_mm256_mul_ps(t, c6), c15)),
                c10,
            );
            _mm256_mul_ps(t3, inner)
        };
        let lerp8 = |a: __m256, p0: __m256, p1: __m256| -> __m256 {
            _mm256_add_ps(p0, _mm256_mul_ps(a, _mm256_sub_ps(p1, p0)))
        };

        let rx_v = unsafe { _mm256_loadu_ps(rx.as_ptr()) };
        let ry_v = unsafe { _mm256_loadu_ps(ry.as_ptr()) };
        let rz_v = unsafe { _mm256_loadu_ps(rz.as_ptr()) };
        let ax_v = smooth8(rx_v);
        let ay_v = if SMEARED {
            smooth8(unsafe { _mm256_loadu_ps(orig_ry.as_ptr()) })
        } else {
            // The plain float stack uses the same fraction for the gradient and the lerp.
            smooth8(ry_v)
        };
        let az_v = smooth8(rz_v);
        let tx = unsafe { _mm256_loadu_si256(GRAD_X.as_ptr() as *const __m256i) };
        let ty = unsafe { _mm256_loadu_si256(GRAD_Y.as_ptr() as *const __m256i) };
        let tz = unsafe { _mm256_loadu_si256(GRAD_Z.as_ptr() as *const __m256i) };
        let onef = _mm256_set1_ps(1.0);
        let rx1 = _mm256_sub_ps(rx_v, onef);
        let ry1 = _mm256_sub_ps(ry_v, onef);
        let rz1 = _mm256_sub_ps(rz_v, onef);
        let v000 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h000.as_ptr() as *const __m256i),
                rx_v,
                ry_v,
                rz_v,
                tx,
                ty,
                tz,
            )
        };
        let v100 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h100.as_ptr() as *const __m256i),
                rx1,
                ry_v,
                rz_v,
                tx,
                ty,
                tz,
            )
        };
        let v010 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h010.as_ptr() as *const __m256i),
                rx_v,
                ry1,
                rz_v,
                tx,
                ty,
                tz,
            )
        };
        let v110 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h110.as_ptr() as *const __m256i),
                rx1,
                ry1,
                rz_v,
                tx,
                ty,
                tz,
            )
        };
        let v001 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h001.as_ptr() as *const __m256i),
                rx_v,
                ry_v,
                rz1,
                tx,
                ty,
                tz,
            )
        };
        let v101 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h101.as_ptr() as *const __m256i),
                rx1,
                ry_v,
                rz1,
                tx,
                ty,
                tz,
            )
        };
        let v011 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h011.as_ptr() as *const __m256i),
                rx_v,
                ry1,
                rz1,
                tx,
                ty,
                tz,
            )
        };
        let v111 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h111.as_ptr() as *const __m256i),
                rx1,
                ry1,
                rz1,
                tx,
                ty,
                tz,
            )
        };

        let x0 = lerp8(ay_v, lerp8(ax_v, v000, v100), lerp8(ax_v, v010, v110));
        let x1 = lerp8(ay_v, lerp8(ax_v, v001, v101), lerp8(ax_v, v011, v111));
        let res = lerp8(az_v, x0, x1);
        let mut out = [0.0f32; 8];
        unsafe { _mm256_storeu_ps(out.as_mut_ptr(), res) };
        out
    }

    /// A single layer's trilinear sample with the eight corners evaluated in one AVX2 gradient
    /// lookup. Bit-identical to [`Self::sample_and_lerp`] (no FMA, same operation order).
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    #[inline]
    #[allow(clippy::too_many_arguments)]
    unsafe fn sample_and_lerp_corners_avx2(
        &self,
        fx: i32,
        fy: i32,
        fz: i32,
        rx: f32,
        ry: f32,
        rz: f32,
        orig_ry: f32,
    ) -> f32 {
        let fx = (fx & 255) as usize;
        let fy = (fy & 255) as usize;
        let fz = (fz & 255) as usize;
        let x0 = usize::from(self.perm_ext(fx));
        let x1 = usize::from(self.perm_ext(fx + 1));
        let xy00 = usize::from(self.perm_ext(x0 + fy));
        let xy01 = usize::from(self.perm_ext(x0 + fy + 1));
        let xy10 = usize::from(self.perm_ext(x1 + fy));
        let xy11 = usize::from(self.perm_ext(x1 + fy + 1));
        let b = |x: usize| u64::from(self.perm_ext(x));
        let packed = b(xy00 + fz)
            | (b(xy10 + fz) << 8)
            | (b(xy01 + fz) << 16)
            | (b(xy11 + fz) << 24)
            | (b(xy00 + fz + 1) << 32)
            | (b(xy10 + fz + 1) << 40)
            | (b(xy01 + fz + 1) << 48)
            | (b(xy11 + fz + 1) << 56);
        unsafe { Self::corners_from_packed(packed, rx, ry, rz, orig_ry) }
    }

    /// Gradient dot products and trilinear lerps for eight packed corner hashes.
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    unsafe fn corners_from_packed(packed: u64, rx: f32, ry: f32, rz: f32, orig_ry: f32) -> f32 {
        use core::arch::x86_64::*;
        unsafe {
            let h = _mm256_cvtepu8_epi32(_mm_cvtsi64_si128(packed as i64));
            let rx_v = _mm256_sub_ps(
                _mm256_set1_ps(rx),
                _mm256_setr_ps(0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0),
            );
            let ry_v = _mm256_sub_ps(
                _mm256_set1_ps(ry),
                _mm256_setr_ps(0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0),
            );
            let rz_v = _mm256_sub_ps(
                _mm256_set1_ps(rz),
                _mm256_setr_ps(0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0),
            );
            let tx = _mm256_loadu_si256(GRAD_X.as_ptr() as *const __m256i);
            let ty = _mm256_loadu_si256(GRAD_Y.as_ptr() as *const __m256i);
            let tz = _mm256_loadu_si256(GRAD_Z.as_ptr() as *const __m256i);
            let dots = grad_dot8_avx2(h, rx_v, ry_v, rz_v, tx, ty, tz);
            // Smooth all three coordinate fractions in one SSE vector (same operation order).
            let t = _mm_set_ps(0.0, rz, orig_ry, rx);
            let t3 = _mm_mul_ps(_mm_mul_ps(t, t), t);
            let inner = _mm_add_ps(
                _mm_mul_ps(
                    _mm_sub_ps(_mm_mul_ps(t, _mm_set1_ps(6.0)), _mm_set1_ps(15.0)),
                    t,
                ),
                _mm_set1_ps(10.0),
            );
            let smooth = _mm_mul_ps(t3, inner);
            let mut s = [0.0f32; 4];
            _mm_storeu_ps(s.as_mut_ptr(), smooth);
            let (ax, ay, az) = (s[0], s[1], s[2]);
            // 4 X-lerps, 2 Y-lerps and the final Z-lerp, in parallel SIMD lanes.
            let even = _mm256_shuffle_ps::<0x88>(dots, dots);
            let odd = _mm256_shuffle_ps::<0xdd>(dots, dots);
            let xl = _mm256_add_ps(
                even,
                _mm256_mul_ps(_mm256_set1_ps(ax), _mm256_sub_ps(odd, even)),
            );
            let x = _mm_movelh_ps(_mm256_castps256_ps128(xl), _mm256_extractf128_ps::<1>(xl));
            let e2 = _mm_shuffle_ps::<0x88>(x, x);
            let o2 = _mm_shuffle_ps::<0xdd>(x, x);
            let yl = _mm_add_ps(e2, _mm_mul_ps(_mm_set1_ps(ay), _mm_sub_ps(o2, e2)));
            let y1v = _mm_shuffle_ps::<0x55>(yl, yl);
            let res = _mm_add_ps(yl, _mm_mul_ps(_mm_set1_ps(az), _mm_sub_ps(y1v, yl)));
            _mm_cvtss_f32(res)
        }
    }

    /// Gradient dots and trilinear lerps for two layers at once: both layers' corner hashes,
    /// coordinate fractions, smooth curves and lerp stages share the AVX2 registers/constants,
    /// with each lane keeping the exact operation order of the single-layer version.
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn corners_from_packed_2x_avx2(
        packed0: u64,
        packed1: u64,
        rx0: f32,
        ry0: f32,
        rz0: f32,
        rx1: f32,
        ry1: f32,
        rz1: f32,
    ) -> (f32, f32) {
        use core::arch::x86_64::*;
        unsafe {
            let h0 = _mm256_cvtepu8_epi32(_mm_cvtsi64_si128(packed0 as i64));
            let h1 = _mm256_cvtepu8_epi32(_mm_cvtsi64_si128(packed1 as i64));
            let dx = _mm256_setr_ps(0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0);
            let dy = _mm256_setr_ps(0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0);
            let dz = _mm256_setr_ps(0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0);
            let x0 = _mm256_sub_ps(_mm256_set1_ps(rx0), dx);
            let y0 = _mm256_sub_ps(_mm256_set1_ps(ry0), dy);
            let z0 = _mm256_sub_ps(_mm256_set1_ps(rz0), dz);
            let x1 = _mm256_sub_ps(_mm256_set1_ps(rx1), dx);
            let y1 = _mm256_sub_ps(_mm256_set1_ps(ry1), dy);
            let z1 = _mm256_sub_ps(_mm256_set1_ps(rz1), dz);
            let tx = _mm256_loadu_si256(GRAD_X.as_ptr() as *const __m256i);
            let ty = _mm256_loadu_si256(GRAD_Y.as_ptr() as *const __m256i);
            let tz = _mm256_loadu_si256(GRAD_Z.as_ptr() as *const __m256i);
            let dots0 = grad_dot8_avx2(h0, x0, y0, z0, tx, ty, tz);
            let dots1 = grad_dot8_avx2(h1, x1, y1, z1, tx, ty, tz);

            // Smooth all six coordinate fractions in one eight-lane pass.
            let t = _mm256_setr_ps(rx0, ry0, rz0, 0.0, rx1, ry1, rz1, 0.0);
            let t3 = _mm256_mul_ps(_mm256_mul_ps(t, t), t);
            let inner = _mm256_add_ps(
                _mm256_mul_ps(
                    _mm256_sub_ps(_mm256_mul_ps(t, _mm256_set1_ps(6.0)), _mm256_set1_ps(15.0)),
                    t,
                ),
                _mm256_set1_ps(10.0),
            );
            let smooth = _mm256_mul_ps(t3, inner);
            let mut s = [0.0f32; 8];
            _mm256_storeu_ps(s.as_mut_ptr(), smooth);
            let (ax0, ay0, az0) = (s[0], s[1], s[2]);
            let (ax1, ay1, az1) = (s[4], s[5], s[6]);

            // Each layer's four X-lerp edges are compacted into one __m128 (exactly like the
            // single-layer path), then both layers' Y and Z lerps run together in one __m256.
            let x_edges = |dots: __m256, ax: f32| -> __m128 {
                let even = _mm256_shuffle_ps::<0x88>(dots, dots);
                let odd = _mm256_shuffle_ps::<0xdd>(dots, dots);
                let axv = _mm256_set1_ps(ax);
                let xl = _mm256_add_ps(even, _mm256_mul_ps(axv, _mm256_sub_ps(odd, even)));
                _mm_movelh_ps(_mm256_castps256_ps128(xl), _mm256_extractf128_ps::<1>(xl))
            };
            let x0 = x_edges(dots0, ax0);
            let x1 = x_edges(dots1, ax1);
            let x = _mm256_insertf128_ps::<1>(_mm256_castps128_ps256(x0), x1);
            let ay8 = _mm256_insertf128_ps::<1>(
                _mm256_castps128_ps256(_mm_set1_ps(ay0)),
                _mm_set1_ps(ay1),
            );
            let az8 = _mm256_insertf128_ps::<1>(
                _mm256_castps128_ps256(_mm_set1_ps(az0)),
                _mm_set1_ps(az1),
            );
            let e2 = _mm256_shuffle_ps::<0x88>(x, x);
            let o2 = _mm256_shuffle_ps::<0xdd>(x, x);
            let yl = _mm256_add_ps(e2, _mm256_mul_ps(ay8, _mm256_sub_ps(o2, e2)));
            let y1v = _mm256_shuffle_ps::<0x55>(yl, yl);
            let res = _mm256_add_ps(yl, _mm256_mul_ps(az8, _mm256_sub_ps(y1v, yl)));
            (
                _mm_cvtss_f32(_mm256_castps256_ps128(res)),
                _mm_cvtss_f32(_mm256_extractf128_ps::<1>(res)),
            )
        }
    }

    /// Two independent corner samples with their permutation lookups interleaved level by
    /// level, so the dependency chains of the two layers overlap in the out-of-order core.
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn sample_corners_2x_avx2(
        a: &FloatPerlin,
        b: &FloatPerlin,
        fx0: i32,
        fy0: i32,
        fz0: i32,
        rx0: f32,
        ry0: f32,
        rz0: f32,
        ory0: f32,
        fx1: i32,
        fy1: i32,
        fz1: i32,
        rx1: f32,
        ry1: f32,
        rz1: f32,
        ory1: f32,
    ) -> (f32, f32) {
        let fx0 = (fx0 & 255) as usize;
        let fy0 = (fy0 & 255) as usize;
        let fz0 = (fz0 & 255) as usize;
        let fx1 = (fx1 & 255) as usize;
        let fy1 = (fy1 & 255) as usize;
        let fz1 = (fz1 & 255) as usize;
        let ax = a.perm_pair(fx0);
        let bx = b.perm_pair(fx1);
        let (x00, x10) = (usize::from(ax.0), usize::from(ax.1));
        let (y00, y10) = (usize::from(bx.0), usize::from(bx.1));
        let ap0 = a.perm_pair(x00 + fy0);
        let bp0 = b.perm_pair(y00 + fy1);
        let ap1 = a.perm_pair(x10 + fy0);
        let bp1 = b.perm_pair(y10 + fy1);
        let (axy00, axy01) = (usize::from(ap0.0), usize::from(ap0.1));
        let (bxy00, bxy01) = (usize::from(bp0.0), usize::from(bp0.1));
        let (axy10, axy11) = (usize::from(ap1.0), usize::from(ap1.1));
        let (bxy10, bxy11) = (usize::from(bp1.0), usize::from(bp1.1));
        let az0 = a.perm_pair(axy00 + fz0);
        let bz0 = b.perm_pair(bxy00 + fz1);
        let az1 = a.perm_pair(axy10 + fz0);
        let bz1 = b.perm_pair(bxy10 + fz1);
        let az2 = a.perm_pair(axy01 + fz0);
        let bz2 = b.perm_pair(bxy01 + fz1);
        let az3 = a.perm_pair(axy11 + fz0);
        let bz3 = b.perm_pair(bxy11 + fz1);
        let (ah000, ah001) = az0;
        let (ah100, ah101) = az1;
        let (ah010, ah011) = az2;
        let (ah110, ah111) = az3;
        let (bh000, bh001) = bz0;
        let (bh100, bh101) = bz1;
        let (bh010, bh011) = bz2;
        let (bh110, bh111) = bz3;
        let pa = u64::from(ah000)
            | (u64::from(ah100) << 8)
            | (u64::from(ah010) << 16)
            | (u64::from(ah110) << 24)
            | (u64::from(ah001) << 32)
            | (u64::from(ah101) << 40)
            | (u64::from(ah011) << 48)
            | (u64::from(ah111) << 56);
        let pb = u64::from(bh000)
            | (u64::from(bh100) << 8)
            | (u64::from(bh010) << 16)
            | (u64::from(bh110) << 24)
            | (u64::from(bh001) << 32)
            | (u64::from(bh101) << 40)
            | (u64::from(bh011) << 48)
            | (u64::from(bh111) << 56);
        debug_assert_eq!(ory0.to_bits(), ry0.to_bits());
        debug_assert_eq!(ory1.to_bits(), ry1.to_bits());
        unsafe { Self::corners_from_packed_2x_avx2(pa, pb, rx0, ry0, rz0, rx1, ry1, rz1) }
    }

    fn get(&self, xi: f64, yi: f64, zi: f64) -> f32 {
        let x = Self::wrap(xi) + self.offset[0];
        let y = Self::wrap(yi) + self.offset[1];
        let z = Self::wrap(zi) + self.offset[2];
        let (fx, rx64) = floor_split(x);
        let (fy, ry64) = floor_split(y);
        let (fz, rz64) = floor_split(z);
        let (rx, ry, rz) = (rx64 as f32, ry64 as f32, rz64 as f32);
        self.sample_and_lerp(fx, fy, fz, rx, ry, rz, ry)
    }

    /// `SmearedPerlinNoise.get`: the y fraction is snapped down to multiples of `fudge_y_scale`.
    fn get_smeared(&self, xi: f64, yi: f64, zi: f64, fudge_y_scale: f64) -> f32 {
        let x = Self::wrap(xi) + self.offset[0];
        let y = Self::wrap(yi) + self.offset[1];
        let z = Self::wrap(zi) + self.offset[2];
        let (fx, rx64) = floor_split(x);
        let (fy, ry) = floor_split(y);
        let (fz, rz64) = floor_split(z);
        let rx = rx64 as f32;
        let rz = rz64 as f32;
        let limit = if yi >= 0.0 && yi < ry { yi } else { ry };
        let fudge = floor_f(limit / fudge_y_scale + f64::from(1.0e-7f32)) * fudge_y_scale;
        self.sample_and_lerp(fx, fy, fz, rx, (ry - fudge) as f32, rz, ry as f32)
    }

    #[allow(clippy::too_many_arguments)]
    fn sample_and_lerp(
        &self,
        fx: i32,
        fy: i32,
        fz: i32,
        rx: f32,
        ry: f32,
        rz: f32,
        orig_ry: f32,
    ) -> f32 {
        let x0 = self.permute(fx);
        let x1 = self.permute(fx + 1);
        let xy00 = self.permute(x0 + fy);
        let xy01 = self.permute(x0 + fy + 1);
        let xy10 = self.permute(x1 + fy);
        let xy11 = self.permute(x1 + fy + 1);
        let d000 = Self::grad_dot(self.permute(xy00 + fz), rx, ry, rz);
        let d100 = Self::grad_dot(self.permute(xy10 + fz), rx - 1.0, ry, rz);
        let d010 = Self::grad_dot(self.permute(xy01 + fz), rx, ry - 1.0, rz);
        let d110 = Self::grad_dot(self.permute(xy11 + fz), rx - 1.0, ry - 1.0, rz);
        let d001 = Self::grad_dot(self.permute(xy00 + fz + 1), rx, ry, rz - 1.0);
        let d101 = Self::grad_dot(self.permute(xy10 + fz + 1), rx - 1.0, ry, rz - 1.0);
        let d011 = Self::grad_dot(self.permute(xy01 + fz + 1), rx, ry - 1.0, rz - 1.0);
        let d111 = Self::grad_dot(self.permute(xy11 + fz + 1), rx - 1.0, ry - 1.0, rz - 1.0);
        let smooth = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        let lerp = |a: f32, p0: f32, p1: f32| p0 + a * (p1 - p0);
        let (ax, ay, az) = (smooth(rx), smooth(orig_ry), smooth(rz));
        #[cfg(target_arch = "x86_64")]
        {
            use core::arch::x86_64::*;
            // 4 parallel X-lerps in one SSE2 __m128 (bit-exact IEEE-754 without FMA).
            let mut out = [0.0f32; 4];
            // SAFETY: SSE2 is baseline on x86_64 and `out` is a valid 4-element f32 array.
            unsafe {
                let p0 = _mm_set_ps(d011, d001, d010, d000);
                let p1 = _mm_set_ps(d111, d101, d110, d100);
                let ax_v = _mm_set1_ps(ax);
                let lx = _mm_add_ps(p0, _mm_mul_ps(ax_v, _mm_sub_ps(p1, p0)));
                _mm_storeu_ps(out.as_mut_ptr(), lx);
            }
            let y0 = lerp(ay, out[0], out[1]);
            let y1 = lerp(ay, out[2], out[3]);
            lerp(az, y0, y1)
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            let lerp2 = |p00: f32, p10: f32, p01: f32, p11: f32| {
                lerp(ay, lerp(ax, p00, p10), lerp(ax, p01, p11))
            };
            lerp(
                az,
                lerp2(d000, d100, d010, d110),
                lerp2(d001, d101, d011, d111),
            )
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn get_8x_xz_avx2(
        &self,
        xs: &[f64],
        zs: &[f64],
        offset: usize,
        freq: f64,
        yi: f64,
    ) -> [f32; 8] {
        use core::arch::x86_64::*;

        let y = Self::wrap(yi) + self.offset[1];
        let (fy, ry64) = floor_split(y);
        let ry = ry64 as f32;
        let smooth_scalar = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        let ay_v = _mm256_set1_ps(smooth_scalar(ry));

        let mut fx_arr = [0i32; 8];
        let mut fz_arr = [0i32; 8];
        let mut rx_arr = [0.0f32; 8];
        let mut rz_arr = [0.0f32; 8];
        let half = f64::from_bits(16_777_216.0f64.to_bits() - 1);
        let half_v = _mm256_set1_pd(half);
        let abs_mask = _mm256_castsi256_pd(_mm256_set1_epi64x(0x7fff_ffff_ffff_ffffu64 as i64));
        let freq_v = _mm256_set1_pd(freq);
        // SAFETY: callers only call this with at least `offset + 8` elements in `xs`/`zs`.
        let (x0, x1, z0, z1) = unsafe {
            (
                _mm256_mul_pd(_mm256_loadu_pd(xs.as_ptr().add(offset)), freq_v),
                _mm256_mul_pd(_mm256_loadu_pd(xs.as_ptr().add(offset + 4)), freq_v),
                _mm256_mul_pd(_mm256_loadu_pd(zs.as_ptr().add(offset)), freq_v),
                _mm256_mul_pd(_mm256_loadu_pd(zs.as_ptr().add(offset + 4)), freq_v),
            )
        };
        let in_range = _mm256_and_pd(
            _mm256_and_pd(
                _mm256_cmp_pd::<_CMP_LT_OQ>(_mm256_and_pd(x0, abs_mask), half_v),
                _mm256_cmp_pd::<_CMP_LT_OQ>(_mm256_and_pd(x1, abs_mask), half_v),
            ),
            _mm256_and_pd(
                _mm256_cmp_pd::<_CMP_LT_OQ>(_mm256_and_pd(z0, abs_mask), half_v),
                _mm256_cmp_pd::<_CMP_LT_OQ>(_mm256_and_pd(z1, abs_mask), half_v),
            ),
        );
        if _mm256_movemask_pd(in_range) == 0xf {
            let offx = _mm256_set1_pd(self.offset[0]);
            let offz = _mm256_set1_pd(self.offset[2]);
            let wx0 = _mm256_add_pd(x0, offx);
            let wx1 = _mm256_add_pd(x1, offx);
            let wz0 = _mm256_add_pd(z0, offz);
            let wz1 = _mm256_add_pd(z1, offz);
            let zero = _mm256_setzero_pd();
            let any_zero = _mm256_movemask_pd(_mm256_or_pd(
                _mm256_or_pd(
                    _mm256_cmp_pd::<_CMP_EQ_OQ>(wx0, zero),
                    _mm256_cmp_pd::<_CMP_EQ_OQ>(wx1, zero),
                ),
                _mm256_or_pd(
                    _mm256_cmp_pd::<_CMP_EQ_OQ>(wz0, zero),
                    _mm256_cmp_pd::<_CMP_EQ_OQ>(wz1, zero),
                ),
            ));
            if any_zero == 0 {
                let a = |w: __m256d, fx: &mut [i32], rx: &mut [f32]| {
                    let fl = _mm256_floor_pd(w);
                    let fi = _mm256_cvttpd_epi32(fl);
                    let fr = _mm256_cvtpd_ps(_mm256_sub_pd(w, fl));
                    // SAFETY: callers pass 4-element output slices.
                    unsafe {
                        _mm_storeu_si128(fx.as_mut_ptr() as *mut __m128i, fi);
                        _mm_storeu_ps(rx.as_mut_ptr(), fr);
                    }
                };
                a(wx0, &mut fx_arr[0..4], &mut rx_arr[0..4]);
                a(wx1, &mut fx_arr[4..8], &mut rx_arr[4..8]);
                a(wz0, &mut fz_arr[0..4], &mut rz_arr[0..4]);
                a(wz1, &mut fz_arr[4..8], &mut rz_arr[4..8]);
            } else {
                for lane in 0..8 {
                    let x = xs[offset + lane] * freq + self.offset[0];
                    let z = zs[offset + lane] * freq + self.offset[2];
                    let (fx, rx64) = floor_split(x);
                    let (fz, rz64) = floor_split(z);
                    fx_arr[lane] = fx;
                    fz_arr[lane] = fz;
                    rx_arr[lane] = rx64 as f32;
                    rz_arr[lane] = rz64 as f32;
                }
            }
        } else {
            for lane in 0..8 {
                let x = Self::wrap(xs[offset + lane] * freq) + self.offset[0];
                let z = Self::wrap(zs[offset + lane] * freq) + self.offset[2];
                let (fx, rx64) = floor_split(x);
                let (fz, rz64) = floor_split(z);
                fx_arr[lane] = fx;
                fz_arr[lane] = fz;
                rx_arr[lane] = rx64 as f32;
                rz_arr[lane] = rz64 as f32;
            }
        }

        let mut h000 = [0i32; 8];
        let mut h100 = [0i32; 8];
        let mut h010 = [0i32; 8];
        let mut h110 = [0i32; 8];
        let mut h001 = [0i32; 8];
        let mut h101 = [0i32; 8];
        let mut h011 = [0i32; 8];
        let mut h111 = [0i32; 8];
        let fy = (fy & 255) as usize;
        for lane in 0..8 {
            let fx = (fx_arr[lane] & 255) as usize;
            let fz = (fz_arr[lane] & 255) as usize;
            let xp = self.perm_pair(fx);
            let (x0, x1) = (usize::from(xp.0), usize::from(xp.1));
            let p0 = self.perm_pair(x0 + fy);
            let p1 = self.perm_pair(x1 + fy);
            let (xy00, xy01) = (usize::from(p0.0), usize::from(p0.1));
            let (xy10, xy11) = (usize::from(p1.0), usize::from(p1.1));
            let z00 = self.perm_pair(xy00 + fz);
            let z10 = self.perm_pair(xy10 + fz);
            let z01 = self.perm_pair(xy01 + fz);
            let z11 = self.perm_pair(xy11 + fz);
            h000[lane] = i32::from(z00.0);
            h001[lane] = i32::from(z00.1);
            h100[lane] = i32::from(z10.0);
            h101[lane] = i32::from(z10.1);
            h010[lane] = i32::from(z01.0);
            h011[lane] = i32::from(z01.1);
            h110[lane] = i32::from(z11.0);
            h111[lane] = i32::from(z11.1);
        }

        // SAFETY: AVX2 is verified by the caller; only basic add/sub/mul (no FMA) is used so
        // rounding is bit-identical to scalar `f32`.
        let rx_v = unsafe { _mm256_loadu_ps(rx_arr.as_ptr()) };
        let rz_v = unsafe { _mm256_loadu_ps(rz_arr.as_ptr()) };
        let ry_v = _mm256_set1_ps(ry);
        let c6 = _mm256_set1_ps(6.0);
        let c15 = _mm256_set1_ps(15.0);
        let c10 = _mm256_set1_ps(10.0);
        let smooth8 = |t: __m256| {
            _mm256_mul_ps(
                _mm256_mul_ps(_mm256_mul_ps(t, t), t),
                _mm256_add_ps(
                    _mm256_mul_ps(t, _mm256_sub_ps(_mm256_mul_ps(t, c6), c15)),
                    c10,
                ),
            )
        };
        let lerp8 = |a: __m256, p0: __m256, p1: __m256| {
            _mm256_add_ps(p0, _mm256_mul_ps(a, _mm256_sub_ps(p1, p0)))
        };
        let ax_v = smooth8(rx_v);
        let az_v = smooth8(rz_v);
        let tx = unsafe { _mm256_loadu_si256(GRAD_X.as_ptr() as *const __m256i) };
        let ty = unsafe { _mm256_loadu_si256(GRAD_Y.as_ptr() as *const __m256i) };
        let tz = unsafe { _mm256_loadu_si256(GRAD_Z.as_ptr() as *const __m256i) };
        let onef = _mm256_set1_ps(1.0);
        let rx1 = _mm256_sub_ps(rx_v, onef);
        let ry1 = _mm256_sub_ps(ry_v, onef);
        let rz1 = _mm256_sub_ps(rz_v, onef);
        let v000 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h000.as_ptr() as *const __m256i),
                rx_v,
                ry_v,
                rz_v,
                tx,
                ty,
                tz,
            )
        };
        let v100 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h100.as_ptr() as *const __m256i),
                rx1,
                ry_v,
                rz_v,
                tx,
                ty,
                tz,
            )
        };
        let v010 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h010.as_ptr() as *const __m256i),
                rx_v,
                ry1,
                rz_v,
                tx,
                ty,
                tz,
            )
        };
        let v110 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h110.as_ptr() as *const __m256i),
                rx1,
                ry1,
                rz_v,
                tx,
                ty,
                tz,
            )
        };
        let v001 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h001.as_ptr() as *const __m256i),
                rx_v,
                ry_v,
                rz1,
                tx,
                ty,
                tz,
            )
        };
        let v101 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h101.as_ptr() as *const __m256i),
                rx1,
                ry_v,
                rz1,
                tx,
                ty,
                tz,
            )
        };
        let v011 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h011.as_ptr() as *const __m256i),
                rx_v,
                ry1,
                rz1,
                tx,
                ty,
                tz,
            )
        };
        let v111 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h111.as_ptr() as *const __m256i),
                rx1,
                ry1,
                rz1,
                tx,
                ty,
                tz,
            )
        };

        let x0 = lerp8(ay_v, lerp8(ax_v, v000, v100), lerp8(ax_v, v010, v110));
        let x1 = lerp8(ay_v, lerp8(ax_v, v001, v101), lerp8(ax_v, v011, v111));
        let res = lerp8(az_v, x0, x1);
        let mut out = [0.0f32; 8];
        unsafe { _mm256_storeu_ps(out.as_mut_ptr(), res) };
        out
    }

    /// Like [`Self::get_8x_xz_avx2`] but all eight lanes share the same `x` coordinate, so
    /// the x/y permutation levels are computed once and the x coordinate vector is not built.
    /// Returns `None` when any coordinate is outside the vector fast path, so the caller can
    /// fall back to the generic kernel for bit-identical `wrap` handling.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn get_8x_xz_fixed_x_avx2(
        &self,
        x: f64,
        zs: &[f64],
        offset: usize,
        freq: f64,
        yi: f64,
    ) -> Option<[f32; 8]> {
        use core::arch::x86_64::*;

        let half = f64::from_bits(16_777_216.0f64.to_bits() - 1);
        let xraw = x * freq;
        if xraw.is_nan() || xraw.abs() >= half {
            return None;
        }
        let xw = xraw + self.offset[0];
        let xfl = floor_f(xw);
        let rx = (xw - xfl) as f32;
        let fx = xfl as i32;
        let y = Self::wrap(yi) + self.offset[1];
        let (fy, ry64) = floor_split(y);
        let ry = ry64 as f32;

        let mut fz_arr = [0i32; 8];
        let mut rz_arr = [0.0f32; 8];
        let half_v = _mm256_set1_pd(half);
        let abs_mask = _mm256_castsi256_pd(_mm256_set1_epi64x(0x7fff_ffff_ffff_ffffu64 as i64));
        let freq_v = _mm256_set1_pd(freq);
        // SAFETY: callers only call this with at least `offset + 8` elements in `zs`.
        let (z0, z1) = unsafe {
            (
                _mm256_mul_pd(_mm256_loadu_pd(zs.as_ptr().add(offset)), freq_v),
                _mm256_mul_pd(_mm256_loadu_pd(zs.as_ptr().add(offset + 4)), freq_v),
            )
        };
        let in_range = _mm256_and_pd(
            _mm256_cmp_pd::<_CMP_LT_OQ>(_mm256_and_pd(z0, abs_mask), half_v),
            _mm256_cmp_pd::<_CMP_LT_OQ>(_mm256_and_pd(z1, abs_mask), half_v),
        );
        if _mm256_movemask_pd(in_range) != 0xf {
            return None;
        }
        let offz = _mm256_set1_pd(self.offset[2]);
        let wz0 = _mm256_add_pd(z0, offz);
        let wz1 = _mm256_add_pd(z1, offz);
        let put = |w: __m256d, fz: &mut [i32], rz: &mut [f32]| {
            let fl = _mm256_floor_pd(w);
            let fi = _mm256_cvttpd_epi32(fl);
            let fr = _mm256_cvtpd_ps(_mm256_sub_pd(w, fl));
            // SAFETY: 4-element output slices.
            unsafe {
                _mm_storeu_si128(fz.as_mut_ptr() as *mut __m128i, fi);
                _mm_storeu_ps(rz.as_mut_ptr(), fr);
            }
        };
        put(wz0, &mut fz_arr[0..4], &mut rz_arr[0..4]);
        put(wz1, &mut fz_arr[4..8], &mut rz_arr[4..8]);

        let fyu = (fy & 255) as usize;
        let xp = self.perm_pair((fx & 255) as usize);
        let (x0, x1) = (usize::from(xp.0), usize::from(xp.1));
        let p0 = self.perm_pair(x0 + fyu);
        let p1 = self.perm_pair(x1 + fyu);
        let (xy00, xy01) = (usize::from(p0.0), usize::from(p0.1));
        let (xy10, xy11) = (usize::from(p1.0), usize::from(p1.1));
        let mut h000 = [0i32; 8];
        let mut h100 = [0i32; 8];
        let mut h010 = [0i32; 8];
        let mut h110 = [0i32; 8];
        let mut h001 = [0i32; 8];
        let mut h101 = [0i32; 8];
        let mut h011 = [0i32; 8];
        let mut h111 = [0i32; 8];
        for lane in 0..8usize {
            let fz = (fz_arr[lane] & 255) as usize;
            let z00 = self.perm_pair(xy00 + fz);
            let z10 = self.perm_pair(xy10 + fz);
            let z01 = self.perm_pair(xy01 + fz);
            let z11 = self.perm_pair(xy11 + fz);
            h000[lane] = i32::from(z00.0);
            h001[lane] = i32::from(z00.1);
            h100[lane] = i32::from(z10.0);
            h101[lane] = i32::from(z10.1);
            h010[lane] = i32::from(z01.0);
            h011[lane] = i32::from(z01.1);
            h110[lane] = i32::from(z11.0);
            h111[lane] = i32::from(z11.1);
        }

        // SAFETY: AVX2 is verified by the caller; only basic add/sub/mul (no FMA) is used so
        // rounding is bit-identical to scalar `f32`.
        let rx_v = _mm256_set1_ps(rx);
        let rz_v = unsafe { _mm256_loadu_ps(rz_arr.as_ptr()) };
        let ry_v = _mm256_set1_ps(ry);
        let c6 = _mm256_set1_ps(6.0);
        let c15 = _mm256_set1_ps(15.0);
        let c10 = _mm256_set1_ps(10.0);
        let smooth8 = |t: __m256| {
            _mm256_mul_ps(
                _mm256_mul_ps(_mm256_mul_ps(t, t), t),
                _mm256_add_ps(
                    _mm256_mul_ps(t, _mm256_sub_ps(_mm256_mul_ps(t, c6), c15)),
                    c10,
                ),
            )
        };
        let lerp8 = |a: __m256, p0: __m256, p1: __m256| {
            _mm256_add_ps(p0, _mm256_mul_ps(a, _mm256_sub_ps(p1, p0)))
        };
        let ax_v = smooth8(rx_v);
        let ay_v = smooth8(ry_v);
        let az_v = smooth8(rz_v);
        let tx = unsafe { _mm256_loadu_si256(GRAD_X.as_ptr() as *const __m256i) };
        let ty = unsafe { _mm256_loadu_si256(GRAD_Y.as_ptr() as *const __m256i) };
        let tz = unsafe { _mm256_loadu_si256(GRAD_Z.as_ptr() as *const __m256i) };
        let onef = _mm256_set1_ps(1.0);
        let rx1 = _mm256_sub_ps(rx_v, onef);
        let ry1 = _mm256_sub_ps(ry_v, onef);
        let rz1 = _mm256_sub_ps(rz_v, onef);
        let v000 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h000.as_ptr() as *const __m256i),
                rx_v,
                ry_v,
                rz_v,
                tx,
                ty,
                tz,
            )
        };
        let v100 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h100.as_ptr() as *const __m256i),
                rx1,
                ry_v,
                rz_v,
                tx,
                ty,
                tz,
            )
        };
        let v010 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h010.as_ptr() as *const __m256i),
                rx_v,
                ry1,
                rz_v,
                tx,
                ty,
                tz,
            )
        };
        let v110 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h110.as_ptr() as *const __m256i),
                rx1,
                ry1,
                rz_v,
                tx,
                ty,
                tz,
            )
        };
        let v001 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h001.as_ptr() as *const __m256i),
                rx_v,
                ry_v,
                rz1,
                tx,
                ty,
                tz,
            )
        };
        let v101 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h101.as_ptr() as *const __m256i),
                rx1,
                ry_v,
                rz1,
                tx,
                ty,
                tz,
            )
        };
        let v011 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h011.as_ptr() as *const __m256i),
                rx_v,
                ry1,
                rz1,
                tx,
                ty,
                tz,
            )
        };
        let v111 = unsafe {
            grad_dot8_avx2(
                _mm256_loadu_si256(h111.as_ptr() as *const __m256i),
                rx1,
                ry1,
                rz1,
                tx,
                ty,
                tz,
            )
        };
        let x0 = lerp8(ay_v, lerp8(ax_v, v000, v100), lerp8(ax_v, v010, v110));
        let x1 = lerp8(ay_v, lerp8(ax_v, v001, v101), lerp8(ax_v, v011, v111));
        let res = lerp8(az_v, x0, x1);
        let mut out = [0.0f32; 8];
        unsafe { _mm256_storeu_ps(out.as_mut_ptr(), res) };
        Some(out)
    }

    /// Uniform-`x` variant of [`Self::accumulate_scaled_xz`] for surface-noise columns.
    #[allow(clippy::too_many_arguments)]
    fn accumulate_scaled_xz_fixed_x(
        &self,
        x: f64,
        y_scaled: f64,
        zs: &[f64],
        freq: f64,
        amplitude: f32,
        acc: &mut [f32],
        use_avx2: bool,
    ) {
        let len = zs.len();
        let mut offset = 0usize;
        #[cfg(target_arch = "x86_64")]
        if use_avx2 {
            while offset + 8 <= len {
                let vals = unsafe { self.get_8x_xz_fixed_x_avx2(x, zs, offset, freq, y_scaled) };
                let vals = match vals {
                    Some(v) => v,
                    None => {
                        let xs8 = [x; 8];
                        unsafe {
                            self.get_8x_xz_avx2(&xs8, &zs[offset..offset + 8], 0, freq, y_scaled)
                        }
                    }
                };
                for lane in 0..8 {
                    acc[offset + lane] += amplitude * vals[lane];
                }
                offset += 8;
            }
        }
        #[cfg(not(target_arch = "x86_64"))]
        let _ = use_avx2;
        for i in offset..len {
            acc[i] += amplitude * self.get(x * freq, y_scaled, zs[i] * freq);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn accumulate_scaled_xz(
        &self,
        xs: &[f64],
        y_scaled: f64,
        zs: &[f64],
        freq: f64,
        amplitude: f32,
        acc: &mut [f32],
        use_avx2: bool,
    ) {
        let len = xs.len();
        let mut offset = 0usize;
        #[cfg(target_arch = "x86_64")]
        if use_avx2 {
            while offset + 8 <= len {
                // SAFETY: `use_avx2` confirmed runtime AVX2 support and `offset + 8 <= len`.
                let vals = unsafe { self.get_8x_xz_avx2(xs, zs, offset, freq, y_scaled) };
                for lane in 0..8 {
                    acc[offset + lane] += amplitude * vals[lane];
                }
                offset += 8;
            }
        }
        #[cfg(not(target_arch = "x86_64"))]
        let _ = use_avx2;
        for i in offset..len {
            acc[i] += amplitude * self.get(xs[i] * freq, y_scaled, zs[i] * freq);
        }
    }
}

/// The two interleaved float stacks of `NormalNoise.createForLegacyNetherBiome`.
pub struct LegacyNetherNoise {
    layers: Vec<(FloatPerlinBox, f64, f32)>,
    avx: AvxArrays,
}

impl std::fmt::Debug for LegacyNetherNoise {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LegacyNetherNoise")
            .field("layers", &self.layers)
            .finish()
    }
}

/// Per-layer frequencies, origins and amplitudes laid out struct-of-arrays (padded to a multiple
/// of 8) so the AVX2 coordinate preparation loads four lanes at a time.
struct AvxArrays {
    freqs: Vec<f64>,
    off_x: Vec<f64>,
    off_y: Vec<f64>,
    off_z: Vec<f64>,
    amps: Vec<f32>,
    /// Precomputed `floor` and fraction of `wrap(0) + offset_y`, used by the many `y = 0`
    /// climate and surface queries so their coordinate preparation skips the y axis.
    y0_i: Vec<i32>,
    y0_r: Vec<f32>,
    max_freq: f64,
}

impl AvxArrays {
    fn new(layers: &[(FloatPerlinBox, f64, f32)]) -> Self {
        let padded = layers.len().div_ceil(8) * 8;
        let mut freqs = vec![0.0f64; padded];
        let mut off_x = vec![0.0f64; padded];
        let mut off_y = vec![0.0f64; padded];
        let mut off_z = vec![0.0f64; padded];
        let mut amps = vec![0.0f32; padded];
        let mut y0_i = vec![0i32; padded];
        let mut y0_r = vec![0.0f32; padded];
        let mut max_freq = 0.0f64;
        for (i, (noise, frequency, amplitude)) in layers.iter().enumerate() {
            freqs[i] = *frequency;
            off_x[i] = noise.0.offset[0];
            off_y[i] = noise.0.offset[1];
            off_z[i] = noise.0.offset[2];
            amps[i] = *amplitude;
            let floor_y = floor_f(off_y[i]);
            y0_i[i] = floor_y as i32;
            y0_r[i] = (off_y[i] - floor_y) as f32;
            if *frequency > max_freq {
                max_freq = *frequency;
            }
        }
        Self {
            freqs,
            off_x,
            off_y,
            off_z,
            amps,
            y0_i,
            y0_r,
            max_freq,
        }
    }
}

/// [`FloatPerlin::wrap`] over four lanes; the common in-range path avoids the scalar fallback.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn wrap4_avx2(v: core::arch::x86_64::__m256d) -> core::arch::x86_64::__m256d {
    use core::arch::x86_64::*;
    let half = f64::from_bits(16_777_216.0f64.to_bits() - 1);
    let below = _mm256_cmp_pd::<_CMP_LT_OQ>(v, _mm256_set1_pd(-half));
    let above = _mm256_cmp_pd::<_CMP_GE_OQ>(v, _mm256_set1_pd(half));
    if _mm256_movemask_pd(_mm256_or_pd(below, above)) == 0 {
        return v;
    }
    let mut lanes = [0.0f64; 4];
    unsafe { _mm256_storeu_pd(lanes.as_mut_ptr(), v) };
    for lane in &mut lanes {
        *lane = FloatPerlin::wrap(*lane);
    }
    unsafe { _mm256_loadu_pd(lanes.as_ptr()) }
}

/// Returns `(floor_f(w) as i32, floor_f(w) as f64)` for four lanes, matching [`floor_f`].
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn floor4_parts_avx2(
    w: core::arch::x86_64::__m256d,
) -> (core::arch::x86_64::__m128i, core::arch::x86_64::__m256d) {
    use core::arch::x86_64::*;
    let trunc_i = _mm256_cvttpd_epi32(w);
    let trunc_f = _mm256_cvtepi32_pd(trunc_i);
    let diff = _mm256_sub_pd(w, trunc_f);
    let neg = _mm256_cmp_pd::<_CMP_LT_OQ>(diff, _mm256_setzero_pd());
    let neg_f = _mm256_and_pd(neg, _mm256_set1_pd(1.0));
    let floor_f = _mm256_sub_pd(trunc_f, neg_f);
    let floor_i = _mm256_cvttpd_epi32(floor_f);
    (floor_i, floor_f)
}

/// Prepares four lanes of `floor_f(wrap(coord * freq) + offset)` and the fractional part.
/// `SPLIT` selects the `floor_split` fractional computation (`frac + neg`) used by the scalar
/// path; `false` selects `w - floor_f(w)` used by the 8-lane path. Both are bit-identical to
/// their scalar counterparts.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline]
#[allow(clippy::too_many_arguments)]
unsafe fn prep_coord4_avx2<const WRAP: bool>(
    coord: f64,
    freqs: *const f64,
    offs: *const f64,
    fi: *mut i32,
    frac: *mut f32,
) {
    use core::arch::x86_64::*;
    let v = _mm256_mul_pd(_mm256_set1_pd(coord), unsafe { _mm256_loadu_pd(freqs) });
    let v = if WRAP { unsafe { wrap4_avx2(v) } } else { v };
    let w = _mm256_add_pd(v, unsafe { _mm256_loadu_pd(offs) });
    let floor_f = _mm256_floor_pd(w);
    let floor_i = _mm256_cvttpd_epi32(floor_f);
    unsafe { _mm_storeu_si128(fi as *mut __m128i, floor_i) };
    let frac_v = _mm256_sub_pd(w, floor_f);
    unsafe { _mm_storeu_ps(frac, _mm256_cvtpd_ps(frac_v)) };
}

struct FloatPerlinBox(FloatPerlin);

impl std::fmt::Debug for FloatPerlinBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FloatPerlin")
    }
}

impl LegacyNetherNoise {
    fn new(
        seed: u64,
        first_octave: i32,
        octave_count: usize,
        base_amplitude: f64,
        modifiers: &[f64],
    ) -> Self {
        // `NormalNoise(Parameters)` with the default (enabled) normalisation.
        let mods: Vec<f64> = if modifiers.is_empty() {
            vec![1.0; octave_count]
        } else {
            modifiers.to_vec()
        };
        let mut amplitude = base_amplitude
            * (0.5f64.powi(-(octave_count as i32 - 1))
                / (0.5f64.powi(-(octave_count as i32)) - 1.0));
        let mut target = 0.0;
        let mut variance = 0.0;
        for &m in &mods {
            if m != 0.0 {
                let a = (amplitude * m).abs();
                target += a;
                let dev = 0.270_224_783_124_521_1 * a;
                variance += dev * dev;
            }
            amplitude *= 0.5;
        }
        let input_deviation = variance.sqrt();
        let normalization = if input_deviation == 0.0 {
            0.0
        } else {
            (target * (1.0 / 3.0)) / (input_deviation * std::f64::consts::SQRT_2)
        };
        let value_factor = (normalization * base_amplitude) as f32;

        let mut random = crate::random::LegacyRandom::new(seed);
        let build = |random: &mut crate::random::LegacyRandom| -> Vec<(FloatPerlinBox, f64, f32)> {
            let octaves = mods.len();
            let zero = -first_octave;
            let mut levels: Vec<Option<FloatPerlin>> = (0..octaves).map(|_| None).collect();
            let zero_octave = FloatPerlin::new(random);
            if zero >= 0 && (zero as usize) < octaves && mods[zero as usize] != 0.0 {
                levels[zero as usize] = Some(zero_octave);
            }
            let mut i = zero - 1;
            while i >= 0 {
                if (i as usize) < octaves && mods[i as usize] != 0.0 {
                    levels[i as usize] = Some(FloatPerlin::new(random));
                } else {
                    for _ in 0..262 {
                        random.next(32);
                    }
                }
                i -= 1;
            }
            let mut factor = 2.0f64.powi(-zero);
            let mut vf = 2.0f64.powi(octaves as i32 - 1) / (2.0f64.powi(octaves as i32) - 1.0);
            let mut out = Vec::new();
            for (ix, level) in levels.into_iter().enumerate() {
                if let Some(noise) = level {
                    out.push((FloatPerlinBox(noise), factor, (vf * mods[ix]) as f32));
                }
                factor *= 2.0;
                vf /= 2.0;
            }
            out
        };
        let first = build(&mut random);
        let second = build(&mut random);
        let mut layers = Vec::new();
        for (noise, frequency, amp) in first {
            layers.push((noise, frequency, amp * value_factor));
        }
        for (noise, frequency, amp) in second {
            layers.push((
                noise,
                frequency * 1.018_126_888_217_522_7,
                amp * value_factor,
            ));
        }
        let avx = AvxArrays::new(&layers);
        Self { layers, avx }
    }

    /// `NoiseStack.get`: float accumulation over the layers.
    pub fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 support verified at runtime above.
            if self.layers.len() == 2 {
                return unsafe { self.get_pair_avx2(x, y, z) };
            }
            if !self.layers.is_empty() {
                return unsafe { self.get_avx2(x, y, z) };
            }
        }
        let mut value = 0.0f32;
        for (noise, frequency, amplitude) in &self.layers {
            value += amplitude * noise.0.get(x * frequency, y * frequency, z * frequency);
        }
        value
    }

    /// The common two-layer stack (one octave in both interleaved stacks) in its own small
    /// AVX2 function: coordinate preparation stays in two-lane registers and the pair sampler
    /// is inlined without the generic loop's stack spills. Bit-identical to [`Self::get_avx2`].
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn get_pair_avx2(&self, x: f64, y: f64, z: f64) -> f32 {
        use core::arch::x86_64::*;
        unsafe {
            debug_assert_eq!(self.layers.len(), 2);
            let half = f64::from_bits(16_777_216.0f64.to_bits() - 1);
            let max_freq = self.avx.max_freq;
            let nowrap_x = x.abs() * max_freq < half;
            let nowrap_y = y.abs() * max_freq < half;
            let nowrap_z = z.abs() * max_freq < half;
            let y_zero = y == 0.0;
            let freqs = _mm_loadu_pd(self.avx.freqs.as_ptr());
            let prep = |coord: f64, offs: *const f64, nowrap: bool| -> (i32, i32, f32, f32) {
                let v = if nowrap {
                    _mm_mul_pd(_mm_set1_pd(coord), freqs)
                } else {
                    let f0 = *self.avx.freqs.get_unchecked(0);
                    let f1 = *self.avx.freqs.get_unchecked(1);
                    _mm_set_pd(FloatPerlin::wrap(coord * f1), FloatPerlin::wrap(coord * f0))
                };
                let w = _mm_add_pd(v, _mm_loadu_pd(offs));
                let fl = _mm_floor_pd(w);
                let fi = _mm_cvttpd_epi32(fl);
                let frac = _mm_cvtpd_ps(_mm_sub_pd(w, fl));
                (
                    _mm_cvtsi128_si32(fi),
                    _mm_extract_epi32::<1>(fi),
                    _mm_cvtss_f32(frac),
                    _mm_cvtss_f32(_mm_shuffle_ps::<0x55>(frac, frac)),
                )
            };
            let (fx0, fx1, rx0, rx1) = prep(x, self.avx.off_x.as_ptr(), nowrap_x);
            let (fy0, fy1, ry0, ry1) = if y_zero {
                (
                    *self.avx.y0_i.get_unchecked(0),
                    *self.avx.y0_i.get_unchecked(1),
                    *self.avx.y0_r.get_unchecked(0),
                    *self.avx.y0_r.get_unchecked(1),
                )
            } else {
                prep(y, self.avx.off_y.as_ptr(), nowrap_y)
            };
            let (fz0, fz1, rz0, rz1) = prep(z, self.avx.off_z.as_ptr(), nowrap_z);
            let a = &self.layers.get_unchecked(0).0.0;
            let b = &self.layers.get_unchecked(1).0.0;
            let (s0, s1) = FloatPerlin::sample_corners_2x_avx2(
                a, b, fx0, fy0, fz0, rx0, ry0, rz0, ry0, fx1, fy1, fz1, rx1, ry1, rz1, ry1,
            );
            let amps = self.avx.amps.as_ptr();
            let m0 = *amps * s0;
            let m1 = *amps.add(1) * s1;
            let mut value = 0.0f32;
            value += m0;
            value += m1;
            value
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn get_avx2(&self, x: f64, y: f64, z: f64) -> f32 {
        let len = self.layers.len();
        let mut value = 0.0f32;
        let mut idx = 0usize;
        let half = f64::from_bits(16_777_216.0f64.to_bits() - 1);
        let max_freq = self.avx.max_freq;
        let nowrap_x = x.abs() * max_freq < half;
        let nowrap_y = y.abs() * max_freq < half;
        let nowrap_z = z.abs() * max_freq < half;
        let y_zero = y == 0.0;
        macro_rules! prep4 {
            ($coord:expr, $freqs:expr, $offs:expr, $fi:expr, $frac:expr, $nowrap:expr) => {{
                if $nowrap {
                    prep_coord4_avx2::<false>($coord, $freqs, $offs, $fi, $frac);
                } else {
                    prep_coord4_avx2::<true>($coord, $freqs, $offs, $fi, $frac);
                }
            }};
        }
        while idx + 8 <= len {
            let mut fx = [0i32; 8];
            let mut fy = [0i32; 8];
            let mut fz = [0i32; 8];
            let mut rx = [0.0f32; 8];
            let mut ry = [0.0f32; 8];
            let mut rz = [0.0f32; 8];
            unsafe {
                // SAFETY: the loop condition proves idx..idx+8 lies within every parallel array.
                let freq0 = self.avx.freqs.as_ptr().add(idx);
                let freq1 = freq0.add(4);
                let ox0 = self.avx.off_x.as_ptr().add(idx);
                let oy0 = self.avx.off_y.as_ptr().add(idx);
                let oz0 = self.avx.off_z.as_ptr().add(idx);
                let (fxp, fyp, fzp) = (fx.as_mut_ptr(), fy.as_mut_ptr(), fz.as_mut_ptr());
                let (rxp, ryp, rzp) = (rx.as_mut_ptr(), ry.as_mut_ptr(), rz.as_mut_ptr());
                prep4!(x, freq0, ox0, fxp, rxp, nowrap_x);
                prep4!(x, freq1, ox0.add(4), fxp.add(4), rxp.add(4), nowrap_x);
                if !y_zero {
                    prep4!(y, freq0, oy0, fyp, ryp, nowrap_y);
                    prep4!(y, freq1, oy0.add(4), fyp.add(4), ryp.add(4), nowrap_y);
                }
                prep4!(z, freq0, oz0, fzp, rzp, nowrap_z);
                prep4!(z, freq1, oz0.add(4), fzp.add(4), rzp.add(4), nowrap_z);
                let (fy_s, ry_s): (&[i32], &[f32]) = if y_zero {
                    (&self.avx.y0_i[idx..idx + 8], &self.avx.y0_r[idx..idx + 8])
                } else {
                    (&fy, &ry)
                };
                let base = self.layers.as_ptr().add(idx);
                let ptrs = [
                    &(*base).0.0,
                    &(*base.add(1)).0.0,
                    &(*base.add(2)).0.0,
                    &(*base.add(3)).0.0,
                    &(*base.add(4)).0.0,
                    &(*base.add(5)).0.0,
                    &(*base.add(6)).0.0,
                    &(*base.add(7)).0.0,
                ];
                let vals = FloatPerlin::sample_and_lerp_nx_avx2::<8, false>(
                    &ptrs, &fx, fy_s, &fz, &rx, ry_s, &rz, ry_s,
                );
                let amps = self.avx.amps.as_ptr().add(idx);
                let m0 = *amps * vals[0];
                let m1 = *amps.add(1) * vals[1];
                let m2 = *amps.add(2) * vals[2];
                let m3 = *amps.add(3) * vals[3];
                let m4 = *amps.add(4) * vals[4];
                let m5 = *amps.add(5) * vals[5];
                let m6 = *amps.add(6) * vals[6];
                let m7 = *amps.add(7) * vals[7];
                value += m0;
                value += m1;
                value += m2;
                value += m3;
                value += m4;
                value += m5;
                value += m6;
                value += m7;
            }
            idx += 8;
        }
        let chunk = len - idx;
        if chunk == 0 {
            return value;
        }
        let mut fx = [0i32; 8];
        let mut fy = [0i32; 8];
        let mut fz = [0i32; 8];
        let mut rx = [0.0f32; 8];
        let mut ry = [0.0f32; 8];
        let mut rz = [0.0f32; 8];
        if chunk < 4 {
            unsafe {
                let fptr = self.avx.freqs.as_ptr().add(idx);
                prep4!(
                    x,
                    fptr,
                    self.avx.off_x.as_ptr().add(idx),
                    fx.as_mut_ptr(),
                    rx.as_mut_ptr(),
                    nowrap_x
                );
                if !y_zero {
                    prep4!(
                        y,
                        fptr,
                        self.avx.off_y.as_ptr().add(idx),
                        fy.as_mut_ptr(),
                        ry.as_mut_ptr(),
                        nowrap_y
                    );
                }
                prep4!(
                    z,
                    fptr,
                    self.avx.off_z.as_ptr().add(idx),
                    fz.as_mut_ptr(),
                    rz.as_mut_ptr(),
                    nowrap_z
                );
                let (fy_s, ry_s): (&[i32], &[f32]) = if y_zero {
                    (&self.avx.y0_i[idx..idx + 8], &self.avx.y0_r[idx..idx + 8])
                } else {
                    (&fy, &ry)
                };
                let amps = &self.avx.amps;
                if chunk == 2 {
                    let p0 = &self.layers[idx].0.0;
                    let p1 = &self.layers[idx + 1].0.0;
                    let (s0, s1) = FloatPerlin::sample_corners_2x_avx2(
                        p0, p1, fx[0], fy_s[0], fz[0], rx[0], ry_s[0], rz[0], ry_s[0], fx[1],
                        fy_s[1], fz[1], rx[1], ry_s[1], rz[1], ry_s[1],
                    );
                    let m0 = amps[idx] * s0;
                    let m1 = amps[idx + 1] * s1;
                    value += m0;
                    value += m1;
                } else {
                    for lane in 0..chunk {
                        let p = &self.layers[idx + lane].0.0;
                        let sample = p.sample_and_lerp_corners_avx2(
                            fx[lane], fy_s[lane], fz[lane], rx[lane], ry_s[lane], rz[lane],
                            ry_s[lane],
                        );
                        value += amps[idx + lane] * sample;
                    }
                }
            }
        } else {
            unsafe {
                let fptr = self.avx.freqs.as_ptr().add(idx);
                let fptr4 = fptr.add(4);
                let ox = self.avx.off_x.as_ptr().add(idx);
                let oy = self.avx.off_y.as_ptr().add(idx);
                let oz = self.avx.off_z.as_ptr().add(idx);
                let (fxp, fyp, fzp) = (fx.as_mut_ptr(), fy.as_mut_ptr(), fz.as_mut_ptr());
                let (rxp, ryp, rzp) = (rx.as_mut_ptr(), ry.as_mut_ptr(), rz.as_mut_ptr());
                prep4!(x, fptr, ox, fxp, rxp, nowrap_x);
                if !y_zero {
                    prep4!(y, fptr, oy, fyp, ryp, nowrap_y);
                }
                prep4!(z, fptr, oz, fzp, rzp, nowrap_z);
                if chunk > 4 {
                    prep4!(x, fptr4, ox.add(4), fxp.add(4), rxp.add(4), nowrap_x);
                    if !y_zero {
                        prep4!(y, fptr4, oy.add(4), fyp.add(4), ryp.add(4), nowrap_y);
                    }
                    prep4!(z, fptr4, oz.add(4), fzp.add(4), rzp.add(4), nowrap_z);
                }
                let (fy_s, ry_s): (&[i32], &[f32]) = if y_zero {
                    (&self.avx.y0_i[idx..idx + 8], &self.avx.y0_r[idx..idx + 8])
                } else {
                    (&fy, &ry)
                };
                let mut ptrs = [&self.layers[idx].0.0; 8];
                for lane in 0..chunk {
                    ptrs[lane] = &self.layers[idx + lane].0.0;
                }
                let vals = match chunk {
                    4 => FloatPerlin::sample_and_lerp_nx_avx2::<4, false>(
                        &ptrs, &fx, fy_s, &fz, &rx, ry_s, &rz, ry_s,
                    ),
                    6 => FloatPerlin::sample_and_lerp_nx_avx2::<6, false>(
                        &ptrs, &fx, fy_s, &fz, &rx, ry_s, &rz, ry_s,
                    ),
                    _ => FloatPerlin::sample_and_lerp_nx_avx2::<8, false>(
                        &ptrs, &fx, fy_s, &fz, &rx, ry_s, &rz, ry_s,
                    ),
                };
                let amps = &self.avx.amps;
                if chunk == 4 {
                    let m0 = amps[idx] * vals[0];
                    let m1 = amps[idx + 1] * vals[1];
                    let m2 = amps[idx + 2] * vals[2];
                    let m3 = amps[idx + 3] * vals[3];
                    value += m0;
                    value += m1;
                    value += m2;
                    value += m3;
                } else if chunk == 6 {
                    let m0 = amps[idx] * vals[0];
                    let m1 = amps[idx + 1] * vals[1];
                    let m2 = amps[idx + 2] * vals[2];
                    let m3 = amps[idx + 3] * vals[3];
                    let m4 = amps[idx + 4] * vals[4];
                    let m5 = amps[idx + 5] * vals[5];
                    value += m0;
                    value += m1;
                    value += m2;
                    value += m3;
                    value += m4;
                    value += m5;
                } else {
                    for lane in 0..chunk {
                        value += amps[idx + lane] * vals[lane];
                    }
                }
            }
        }
        value
    }

    /// Evaluates `(xs[i], y, zs[i])` across every octave layer with AVX2 8-wide SIMD,
    /// preserving the exact layer-by-layer IEEE-754 float accumulation order of [`Self::get`].
    pub fn get_batch_xz(&self, xs: &[f64], y: f64, zs: &[f64], out: &mut [f32]) {
        debug_assert_eq!(xs.len(), zs.len());
        debug_assert_eq!(xs.len(), out.len());
        out.fill(0.0);
        #[cfg(target_arch = "x86_64")]
        let use_avx2 = xs.len() >= 8 && std::arch::is_x86_feature_detected!("avx2");
        #[cfg(not(target_arch = "x86_64"))]
        let use_avx2 = false;
        if use_avx2 {
            let x0 = xs[0];
            if xs[1..].iter().all(|&x| x.to_bits() == x0.to_bits()) {
                for (noise, frequency, amplitude) in &self.layers {
                    noise.0.accumulate_scaled_xz_fixed_x(
                        x0,
                        y * frequency,
                        zs,
                        *frequency,
                        *amplitude,
                        out,
                        use_avx2,
                    );
                }
                return;
            }
        }
        for (noise, frequency, amplitude) in &self.layers {
            noise.0.accumulate_scaled_xz(
                xs,
                y * frequency,
                zs,
                *frequency,
                *amplitude,
                out,
                use_avx2,
            );
        }
    }
}

#[cfg(test)]
mod float_perlin_batch_tests {
    use super::*;

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn packed_gradients_match_scalar_for_every_permutation_byte() {
        use core::arch::x86_64::*;
        if !std::arch::is_x86_feature_detected!("avx2") {
            return;
        }
        for i in (0..256).step_by(8) {
            for (x, y, z) in [(0.25, -0.75, 0.125), (-0.0, 0.0, -0.0), (0.0, -0.0, 0.0)] {
                let hashes: [i32; 8] = std::array::from_fn(|lane| i + lane as i32);
                let mut out = [0.0f32; 8];
                // SAFETY: runtime AVX2 check above and all buffers are 32 bytes.
                unsafe {
                    let dots = grad_dot8_avx2(
                        _mm256_loadu_si256(hashes.as_ptr().cast()),
                        _mm256_set1_ps(x),
                        _mm256_set1_ps(y),
                        _mm256_set1_ps(z),
                        _mm256_loadu_si256(GRAD_X.as_ptr().cast()),
                        _mm256_loadu_si256(GRAD_Y.as_ptr().cast()),
                        _mm256_loadu_si256(GRAD_Z.as_ptr().cast()),
                    );
                    _mm256_storeu_ps(out.as_mut_ptr(), dots);
                }
                assert_eq!(
                    out.map(f32::to_bits),
                    hashes.map(|h| FloatPerlin::grad_dot(h, x, y, z).to_bits())
                );
            }
        }
    }

    #[test]
    fn float_perlin_and_legacy_nether_batch_xz_are_bit_identical_to_scalar() {
        let mut rng = crate::random::XoroshiroRandom::from_seed(0x9E37_79B9_7F4A_7C15);
        let noise = NormalNoise::with_base_amplitude(&mut rng, -7, &[1.0, 1.0, 1.0, 1.0], 1.0);
        let legacy =
            LegacyNetherNoise::new(0x9E37_79B9_7F4A_7C15, -7, 4, 1.0, &[1.0, 1.0, 1.0, 1.0]);
        let mut xs = [0.0f64; 25];
        let mut zs = [0.0f64; 25];
        for i in 0..25 {
            xs[i] = (i as f64 - 12.0) * 4.0 + if i == 24 { 16_777_300.0 } else { 0.0 };
            zs[i] = ((i % 5) as f64 - 2.0) * 7.25;
        }
        let mut out = [0.0f64; 25];
        noise.get_batch_xz(&xs, 68.0, &zs, &mut out);
        let mut legacy_out = [0.0f32; 25];
        legacy.get_batch_xz(&xs, 68.0, &zs, &mut legacy_out);
        for i in 0..25 {
            assert_eq!(
                out[i].to_bits(),
                noise.get_value(xs[i], 68.0, zs[i]).to_bits(),
                "NormalNoise mismatch at index {i}"
            );
            assert_eq!(
                legacy_out[i].to_bits(),
                legacy.get(xs[i], 68.0, zs[i]).to_bits(),
                "LegacyNetherNoise mismatch at index {i}"
            );
        }
    }
}

/// Reports the CPU SIMD path the worldgen noise uses (runtime-dispatched, scalar fallback).
pub fn simd_capability_summary() -> &'static str {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            "x86_64 AVX2 (runtime-dispatched SIMD active)"
        } else {
            "x86_64 scalar fallback (AVX2 not detected)"
        }
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        "portable scalar"
    }
}

#[cfg(test)]
mod simd_summary_tests {
    #[test]
    fn simd_summary_names_a_path() {
        assert!(!super::simd_capability_summary().is_empty());
    }
}
