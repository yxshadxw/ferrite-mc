//! Asking the processor for memory before it is needed.

/// Has the cache line at `place` brought in while the program goes on. Loops over things that lie
/// far apart in memory otherwise wait for each of them in turn.
#[inline(always)]
pub fn fetch<T>(place: *const T) {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
        // SAFETY: a hint that changes nothing the program can see and never faults, whatever the
        // address is.
        unsafe { _mm_prefetch::<_MM_HINT_T0>(place.cast()) };
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = place;
}

/// [`fetch`] for `len` bytes from `place` on.
#[inline]
pub fn fetch_bytes(place: *const u8, len: usize) {
    for offset in (0..len).step_by(64) {
        fetch(place.wrapping_add(offset));
    }
}
