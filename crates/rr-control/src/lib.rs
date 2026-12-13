//! rr-control — part of Resonate Recorder.

pub fn crate_name() -> &'static str {
    "rr-control"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_test() {
        assert_eq!(crate_name(), "rr-control");
    }
}
