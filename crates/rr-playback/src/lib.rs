//! rr-playback — On-Set Show/Cue Playback Engine & Sample Pad for Resonate Recorder.

pub fn crate_name() -> &'static str {
    "rr-playback"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_test() {
        assert_eq!(crate_name(), "rr-playback");
    }
}
