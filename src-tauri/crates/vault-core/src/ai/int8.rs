//! Responsibilities: the int8 form both semantic indexes store vectors in, and the dot
//! product their scores are read with.
//! Not responsible for: where vectors are stored, or which ones a search reads.
//! Failure modes: a code overflows `i8`, `-x` and `x` quantize to codes of different size, or
//! a score depends on how the components were split into lanes beyond float rounding.

/// A vector stored as one scale and one signed byte per component.
///
/// Symmetric per-vector max-abs scaling: zero stays zero (no offset to store) and the error
/// of each component is at most `scale / 2`.
#[derive(Debug, Clone, PartialEq)]
pub struct Int8Vector {
    /// `f ≈ code * scale`; `0.0` for an all-zero vector.
    pub scale: f32,
    /// Codes in `[-127, 127]`, one per component.
    pub codes: Vec<i8>,
}

/// Quantizes `vector` to `[-127, 127]`. 127, not 128, keeps the range symmetric, so `-x` and
/// `x` get opposite codes and no code overflows `i8`. An all-zero vector gets scale 0 and
/// all-zero codes, which read back as the exact original.
pub fn quantize_int8(vector: &[f32]) -> Int8Vector {
    let max_abs = vector.iter().fold(0.0f32, |acc, &value| acc.max(value.abs()));
    if max_abs == 0.0 {
        return Int8Vector { scale: 0.0, codes: vec![0i8; vector.len()] };
    }
    let scale = max_abs / 127.0;
    let codes =
        vector.iter().map(|&value| (value / scale).round().clamp(-127.0, 127.0) as i8).collect();
    Int8Vector { scale, codes }
}

/// The dot product of `query` with a stored vector's `codes` (bytes of `i8`), times `scale`.
/// Independent lanes let the compiler vectorise without a loop-carried f32 reduction.
pub(crate) fn scaled_dot(query: &[f32], codes: &[u8], scale: f32) -> f32 {
    let mut sums = [0f32; 8];
    let mut q = query.chunks_exact(8);
    let mut c = codes.chunks_exact(8);
    for (q, c) in q.by_ref().zip(c.by_ref()) {
        for lane in 0..8 {
            sums[lane] += q[lane] * c[lane] as i8 as f32;
        }
    }
    let mut sum = sums.into_iter().sum::<f32>();
    for (q, c) in q.remainder().iter().zip(c.remainder()) {
        sum += q * *c as i8 as f32;
    }
    scale * sum
}
