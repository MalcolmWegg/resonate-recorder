//! An ASIO driver runs inside the program that uses it: a bad one takes the recorder down with
//! it, or never comes back. So every driver is tried in a process of its own first (this same
//! program, started with a flag). Only that process dies.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// In front of the answer: a driver may print something of its own.
const ANSWER: &str = "RR-ASIO ";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub inputs: u16,
    pub outputs: u16,
    pub sample_rate: u32,
    /// Its samples come in a form that can be read.
    pub readable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trial {
    Works(Found),
    /// Installed, but its interface is not connected or taken by another program.
    NotThere,
    Crashes,
    Hangs,
}

impl Trial {
    /// Never load it into the recorder.
    pub fn is_dangerous(&self) -> bool {
        matches!(self, Self::Crashes | Self::Hangs)
    }

    /// What the operator should know about the driver `name`.
    pub fn problem(&self, name: &str) -> Option<String> {
        match self {
            Self::Works(f) if f.readable => None,
            Self::Works(_) => Some(format!(
                "ASIO driver {name}: its sample format is not supported"
            )),
            Self::NotThere => Some(format!(
                "ASIO driver {name}: its interface is not connected or in use"
            )),
            Self::Crashes => Some(format!("ASIO driver {name} CRASHED when tried and is left out. Install it again or remove it, then restart this app")),
            Self::Hangs => Some(format!("ASIO driver {name} DID NOT ANSWER and is left out. Install it again or remove it, then restart this app")),
        }
    }
}

/// The answer the trying process prints last.
pub fn answer(found: Option<&Found>) -> String {
    let json = serde_json::to_string(&found).unwrap_or_default();
    format!("{ANSWER}{json}")
}

/// Run `cmd` and see how it ends.
pub fn try_driver(mut cmd: Command, limit: Duration) -> Trial {
    let started = Instant::now();
    let child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return Trial::NotThere;
    };
    let (tx, rx) = mpsc::channel();
    if let Some(mut out) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = out.read_to_end(&mut text);
            let _ = tx.send(String::from_utf8_lossy(&text).into_owned());
        });
    }
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < limit => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Trial::Hangs;
            }
        }
    };
    let text = rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    let json = text.lines().rev().find_map(|l| l.strip_prefix(ANSWER));
    match json.and_then(|j| serde_json::from_str::<Option<Found>>(j).ok()) {
        Some(Some(found)) if status.success() => Trial::Works(found),
        Some(None) if status.success() => Trial::NotThere,
        // An answer alone is not enough: it may crash when it is let go.
        _ => Trial::Crashes,
    }
}

/// May the driver `wanted` be loaded? `cpal` loads one after the other until it finds it, so
/// those before it must be harmless too, and one that is gone would make it load them all.
/// `drivers` in the order Windows gives them.
pub fn may_load(drivers: &[(String, Trial)], wanted: &str) -> Result<(), String> {
    let at = drivers
        .iter()
        .position(|(n, _)| n == wanted)
        .ok_or_else(|| format!("ASIO driver {wanted} is not installed"))?;
    match drivers[..=at].iter().find(|(_, t)| t.is_dangerous()) {
        None => Ok(()),
        Some((bad, trial)) => {
            let problem = trial.problem(bad).unwrap_or_default();
            Err(if bad == wanted {
                problem
            } else {
                format!("ASIO driver {wanted} cannot be reached. {problem}")
            })
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str) -> Trial {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", script]);
        try_driver(cmd, Duration::from_millis(700))
    }

    #[test]
    fn a_bad_driver_is_told_from_a_good_one_and_never_waited_for() {
        let good = Found {
            inputs: 32,
            outputs: 32,
            sample_rate: 48_000,
            readable: true,
        };
        let says = format!("echo loading; echo '{}'", answer(Some(&good)));
        assert_eq!(sh(&says), Trial::Works(good));
        assert_eq!(sh(&format!("echo '{}'", answer(None))), Trial::NotThere);
        assert_eq!(sh(&format!("{says}; kill -SEGV $$")), Trial::Crashes);
        assert_eq!(sh("exit 0"), Trial::Crashes, "ended without an answer");
        let started = Instant::now();
        assert_eq!(sh("exec sleep 30"), Trial::Hangs);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn nothing_is_loaded_that_would_load_a_dangerous_one() {
        let drivers = [
            ("A".to_owned(), Trial::NotThere),
            ("B".to_owned(), Trial::Hangs),
            ("C".to_owned(), Trial::NotThere),
        ];
        assert_eq!(may_load(&drivers, "A"), Ok(()));
        let refused = |wanted| may_load(&drivers, wanted).expect_err("refused");
        assert!(refused("B").starts_with("ASIO driver B DID NOT ANSWER"));
        assert!(refused("C").contains("C cannot be reached. ASIO driver B"));
        assert!(refused("Uninstalled").contains("not installed"));
    }
}
