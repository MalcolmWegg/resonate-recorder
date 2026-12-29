//! Levels in dBFS.

/// Red clip latch threshold (`-0.5 dBFS`, `docs/MIXER_JUDGMENT.md` §6).
pub const CLIP_THRESHOLD_DBFS: f32 = -0.5;
/// Floor in dBFS for digital silence.
pub const FLOOR_DBFS: f32 = -96.0;

/// Convert linear peak/RMS (`>= 0.0`) to dBFS clamped at [`FLOOR_DBFS`].
#[inline]
pub fn linear_to_dbfs(linear: f32) -> f32 {
    if linear.is_nan() || linear <= 1e-5 {
        FLOOR_DBFS
    } else if !linear.is_finite() {
        0.0
    } else {
        (20.0 * linear.log10()).clamp(FLOOR_DBFS, 0.0)
    }
}
