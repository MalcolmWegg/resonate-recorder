//! The forms in which ASIO drivers hand over samples, all with the lowest byte first.

/// How one sample lies in the driver's memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sample {
    I16,
    /// Three bytes each.
    I24,
    I32,
    /// Four bytes each, of which only the lower so many bits count.
    Low(u8),
    F32,
    F64,
}

impl Sample {
    /// From the numbers in the ASIO SDK.
    pub fn from_asio(kind: i32) -> Option<Self> {
        Some(match kind {
            16 => Self::I16,
            17 => Self::I24,
            18 => Self::I32,
            19 => Self::F32,
            20 => Self::F64,
            24 => Self::Low(16),
            25 => Self::Low(18),
            26 => Self::Low(20),
            27 => Self::Low(24),
            _ => return None,
        })
    }

    pub fn bytes(self) -> usize {
        match self {
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I32 | Self::Low(_) | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    /// `b` holds [`Self::bytes`] bytes.
    pub fn read(self, b: &[u8]) -> f32 {
        let whole = |v: i32| (f64::from(v) / 2_147_483_648.0) as f32;
        match (self, b) {
            (Self::I16, &[a, b]) => f32::from(i16::from_le_bytes([a, b])) / 32_768.0,
            (Self::I24, &[a, b, c]) => whole(i32::from_le_bytes([0, a, b, c])),
            (Self::I32, &[a, b, c, d]) => whole(i32::from_le_bytes([a, b, c, d])),
            (Self::Low(bits), &[a, b, c, d]) => {
                whole(i32::from_le_bytes([a, b, c, d]) << (32 - bits))
            }
            (Self::F32, &[a, b, c, d]) => f32::from_le_bytes([a, b, c, d]),
            (Self::F64, &[a, b, c, d, e, f, g, h]) => {
                f64::from_le_bytes([a, b, c, d, e, f, g, h]) as f32
            }
            _ => 0.0,
        }
    }

    pub fn write(self, s: f32, to: &mut [u8]) {
        let s = if s.is_finite() { s } else { 0.0 };
        let whole = (f64::from(s.clamp(-1.0, 1.0)) * f64::from(i32::MAX)) as i32;
        let put = |to: &mut [u8], from: &[u8]| {
            for (d, s) in to.iter_mut().zip(from) {
                *d = *s;
            }
        };
        match self {
            Self::I16 => put(to, &((whole >> 16) as i16).to_le_bytes()),
            Self::I24 => put(to, &whole.to_le_bytes()[1..]),
            Self::I32 => put(to, &whole.to_le_bytes()),
            Self::Low(bits) => put(to, &(whole >> (32 - bits)).to_le_bytes()),
            Self::F32 => put(to, &s.to_le_bytes()),
            Self::F64 => put(to, &f64::from(s).to_le_bytes()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_gives_back_what_was_put_in() {
        for kind in 0..64 {
            let Some(form) = Sample::from_asio(kind) else {
                continue;
            };
            let step = match form {
                Sample::I16 | Sample::Low(16) => 1.0 / 32_768.0,
                Sample::Low(18) => 1.0 / 131_072.0,
                Sample::Low(20) => 1.0 / 524_288.0,
                _ => 1.0 / 8_388_608.0,
            };
            for s in [-1.0, -0.5, -0.001, 0.0, 0.001, 0.25, 0.9999, 1.0_f32] {
                let mut b = vec![0; form.bytes()];
                form.write(s, &mut b);
                let back = form.read(&b);
                assert!((back - s).abs() <= 1.01 * step, "{form:?} {s} {back}");
            }
            let mut b = vec![9; form.bytes()];
            form.write(f32::NAN, &mut b);
            assert_eq!(form.read(&b), 0.0, "{form:?}");
        }
    }

    #[test]
    fn full_scale_is_where_it_belongs() {
        assert_eq!(Sample::I16.read(&[0, 0x80]), -1.0);
        assert_eq!(Sample::I24.read(&[0, 0, 0x80]), -1.0);
        assert_eq!(Sample::I24.read(&[0, 0, 0x40]), 0.5);
        assert_eq!(Sample::I32.read(&[0, 0, 0, 0xC0]), -0.5);
        // 24 bits at the bottom, whatever the driver left above them.
        assert_eq!(Sample::Low(24).read(&[0, 0, 0x40, 0xAA]), 0.5);
        assert_eq!(Sample::F32.read(&0.3_f32.to_le_bytes()), 0.3);
        assert_eq!(Sample::I32.read(&[1]), 0.0, "never outside its bytes");
    }
}
