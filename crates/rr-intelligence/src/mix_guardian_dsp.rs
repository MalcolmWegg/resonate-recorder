//! Pure DSP math kernels for `MixGuardianAnalyzer` (zero heap allocations).

use std::f32::consts::PI;

/// Compute `(rms, peak, zero_crossing_rate)` for a mono sample slice.
pub(crate) fn block_stats(samples: &[f32]) -> (f32, f32, f32) {
    let mut sum_sq = 0.0f64;
    let mut peak = 0.0f32;
    let mut zc = 0usize;
    let mut prev = 0.0f32;
    for (i, &s) in samples.iter().enumerate() {
        let a = s.abs();
        if a > peak {
            peak = a;
        }
        sum_sq += (s as f64) * (s as f64);
        if i > 0 && ((s >= 0.0) != (prev >= 0.0)) {
            zc += 1;
        }
        prev = s;
    }
    let rms = (sum_sq / samples.len().max(1) as f64).sqrt() as f32;
    let zcr = zc as f32 / samples.len().max(1) as f32;
    (rms, peak, zcr)
}

/// Convert linear amplitude into dBFS (clamped at `-120.0` for silence).
pub(crate) fn linear_to_dbfs(v: f32) -> f32 {
    if v <= 1e-6 {
        -120.0
    } else {
        20.0 * v.log10()
    }
}

/// Normalized single-frequency Goertzel average power (`~0.5 * A^2` for a sine of amplitude `A`).
pub(crate) fn goertzel_power(samples: &[f32], sample_rate: f32, target_hz: f32) -> f32 {
    let n = samples.len();
    if n == 0 || target_hz <= 0.0 || target_hz >= sample_rate * 0.5 {
        return 0.0;
    }
    let omega = 2.0 * PI * target_hz / sample_rate;
    let coeff = 2.0 * omega.cos();
    let mut q1 = 0.0f32;
    let mut q2 = 0.0f32;
    for &x in samples {
        let q0 = coeff * q1 - q2 + x;
        q2 = q1;
        q1 = q0;
    }
    let mag_sq = (q1 * q1 + q2 * q2 - coeff * q1 * q2).max(0.0);
    (2.0 * mag_sq) / ((n as f32) * (n as f32))
}

/// Find the strongest negative normalized cross-correlation `(min_r, lag_samples)` within `±max_lag`.
pub(crate) fn min_cross_correlation(a: &[f32], b: &[f32], max_lag: usize) -> (f32, isize) {
    let n = a.len().min(b.len());
    let mut min_r = 1.0f32;
    let mut best_lag = 0isize;
    let lag_bound = max_lag as isize;
    // Step by 2 samples for speed while always checking exact 0-lag polarity inversion.
    let mut lag = -lag_bound;
    while lag <= lag_bound {
        let r = normalized_corr_at_lag(a, b, n, lag);
        if r < min_r {
            min_r = r;
            best_lag = lag;
        }
        lag += 2;
    }
    let r0 = normalized_corr_at_lag(a, b, n, 0);
    if r0 < min_r {
        min_r = r0;
        best_lag = 0;
    }
    (min_r, best_lag)
}

fn normalized_corr_at_lag(a: &[f32], b: &[f32], n: usize, lag: isize) -> f32 {
    let (a_start, b_start, len) = if lag >= 0 {
        let l = lag as usize;
        if l >= n {
            return 0.0;
        }
        (0, l, n - l)
    } else {
        let l = (-lag) as usize;
        if l >= n {
            return 0.0;
        }
        (l, 0, n - l)
    };
    let mut dot = 0.0f64;
    let mut ea = 0.0f64;
    let mut eb = 0.0f64;
    for i in 0..len {
        let va = a[a_start + i] as f64;
        let vb = b[b_start + i] as f64;
        dot += va * vb;
        ea += va * va;
        eb += vb * vb;
    }
    let denom = (ea * eb).sqrt();
    if denom <= 1e-12 {
        0.0
    } else {
        (dot / denom) as f32
    }
}
