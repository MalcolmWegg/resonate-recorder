//! Track input routing helpers: a track is either patched to a hardware input channel
//! (`Some(ch)`) or unpatched (`None`, silent). On the IPC wire an unpatched track is `-1`
//! so the React side keeps a plain `number` type.

/// Wire sentinel for "no hardware input routed to this track".
pub const UNPATCHED_WIRE: i64 = -1;

/// Recorder channel-map sentinel: any source index `>= input channels` that is this
/// value writes digital silence rather than wrapping onto another input.
pub const UNPATCHED_SRC: usize = usize::MAX;

/// Convert an IPC wire value (`-1` or any negative = unpatched) to a typed route.
pub fn from_wire(value: i64) -> Option<usize> {
    usize::try_from(value).ok()
}

/// Convert a typed route to its IPC wire value.
pub fn to_wire(route: Option<usize>) -> i64 {
    route
        .and_then(|ch| i64::try_from(ch).ok())
        .unwrap_or(UNPATCHED_WIRE)
}

/// `serde(with = ...)` adapter serializing `Option<usize>` as `i64` (`-1` = unpatched).
/// Deserialization also accepts `null` for robustness.
pub mod serde_opt_source {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &Option<usize>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_i64(super::to_wire(*v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<usize>, D::Error> {
        let raw = Option::<i64>::deserialize(d)?;
        Ok(raw.and_then(super::from_wire))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Probe {
        #[serde(with = "serde_opt_source")]
        src: Option<usize>,
    }

    #[test]
    fn wire_roundtrip_maps_negative_to_unpatched() {
        assert_eq!(from_wire(-1), None);
        assert_eq!(from_wire(-42), None);
        assert_eq!(from_wire(3), Some(3));
        assert_eq!(to_wire(None), -1);
        assert_eq!(to_wire(Some(7)), 7);
    }

    #[test]
    fn serde_emits_minus_one_and_accepts_null() -> Result<(), serde_json::Error> {
        assert_eq!(
            serde_json::to_string(&Probe { src: None })?,
            r#"{"src":-1}"#
        );
        assert_eq!(
            serde_json::to_string(&Probe { src: Some(2) })?,
            r#"{"src":2}"#
        );
        let a: Probe = serde_json::from_str(r#"{"src":null}"#)?;
        let b: Probe = serde_json::from_str(r#"{"src":5}"#)?;
        assert_eq!(a.src, None);
        assert_eq!(b.src, Some(5));
        Ok(())
    }
}
