//! rr-timecode — part of Resonate Recorder.

pub fn crate_name() -> &'static str {
    "rr-timecode"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_test() {
        assert_eq!(crate_name(), "rr-timecode");
    }
}
