//! What the measurements of the test mean for a take.

use std::time::Duration;

use rr_diagnostics::{CheckStatus, PreflightItem, PreflightReport};

use super::work::{DriveSeen, InputSeen, Seen, PAUSE};
use crate::system::hold_memory::Held;

/// Sound that waits for a drive this long is a warning, and this long a refusal: a take gives a
/// drive up after a minute.
const SLOW_SECS: f64 = 3.0;
const TOO_SLOW_SECS: f64 = 15.0;
/// Interfaces with many channels have less room than `keep_alive::STALL`.
const TOO_LONG: Duration = Duration::from_millis(700);
const LITTLE_MB: u64 = 1_000;
const TOO_LITTLE_MB: u64 = 300;

type Verdict = (CheckStatus, String, Option<String>);

fn item(id: &str, label: &str, (status, detail, remediation): Verdict) -> PreflightItem {
    PreflightItem {
        id: id.into(),
        label: label.into(),
        status,
        detail,
        remediation,
    }
}

fn pass(detail: String) -> Verdict {
    (CheckStatus::Pass, detail, None)
}

fn warn(detail: String, what: &str) -> Verdict {
    (CheckStatus::Warn, detail, Some(what.into()))
}

fn fail(detail: String, what: &str) -> Verdict {
    (CheckStatus::Fail, detail, Some(what.into()))
}

fn input(seen: Option<&InputSeen>, secs: f64) -> Verdict {
    let Some(i) = seen else {
        let text = "No interface is open: only the computer and the drives were tested";
        return (CheckStatus::Unknown, text.into(), None);
    };
    let look = "Check cable, clock and driver of the interface, then test again";
    if let Some(t) = &i.trouble {
        return fail(t.clone(), look);
    }
    if i.restarts > 0 {
        return fail(format!("The input stopped {} times", i.restarts), look);
    }
    if i.lost_ms > 0 {
        let text = format!("{} ms of sound were lost", i.lost_ms);
        return fail(text, look);
    }
    if i.secs < secs * 0.98 {
        let text = format!("Only {:.1} s of sound came in {secs:.0} s", i.secs);
        return fail(text, look);
    }
    pass(format!("{:.0} s of sound, nothing lost", i.secs))
}

fn stalls(longest: Duration, how_many: u32) -> Verdict {
    let ms = longest.as_millis();
    let what = "Close other programs, turn off power saving and run CHECK DRIVERS below";
    if longest <= PAUSE {
        return pass(format!("Longest pause {ms} ms"));
    }
    let text = format!("The computer stood still {how_many} times, at most {ms} ms");
    if longest < TOO_LONG {
        let safe = format!("{text}. The buffer covers that");
        return warn(safe, what);
    }
    fail(format!("{text}. Sound would be lost"), what)
}

fn drive(d: &DriveSeen) -> Verdict {
    let what = "Do not use this drive for the next take before a test goes well";
    if let Some(e) = &d.error {
        return fail(e.clone(), what);
    }
    let text = format!(
        "{} MB written, longest wait {:.1} s, closed in {:.1} s",
        d.written_mb, d.waited_secs, d.close_secs
    );
    let slowest = d.waited_secs.max(d.close_secs);
    if slowest >= TOO_SLOW_SECS {
        return fail(text, "This drive is too slow for so many tracks");
    }
    if slowest >= SLOW_SECS {
        return warn(text, "This drive only just keeps up. A faster one is safer");
    }
    pass(text)
}

fn memory(least_free: Option<u64>) -> Verdict {
    let what = "Close other programs";
    match least_free {
        None => (CheckStatus::Unknown, "Not measured here".into(), None),
        Some(mb) if mb < TOO_LITTLE_MB => fail(format!("Only {mb} MB were free"), what),
        Some(mb) if mb < LITTLE_MB => warn(format!("Only {mb} MB were free"), what),
        Some(mb) => pass(format!("{:.1} GB were free", mb as f64 / 1_000.0)),
    }
}

fn swap(held: &Held) -> Verdict {
    match held {
        Held::Yes(how) => pass(format!("Stays out of the swap file: {how}")),
        Held::NotNeeded => pass("This computer uses no swap file".into()),
        Held::Unknown => (CheckStatus::Unknown, "Not known here".into(), None),
        Held::No => warn(
            "The computer may move the recorder's memory to a disk".into(),
            if cfg!(windows) {
                "Close other programs, so that there is enough memory"
            } else {
                "Turn the swap file off, or allow unlimited memlock for your user in /etc/security/limits.conf"
            },
        ),
    }
}

pub(super) fn judge(seen: &Seen, held: &Held) -> PreflightReport {
    let mut items = vec![
        item(
            "test_input",
            "Sound input",
            input(seen.input.as_ref(), seen.secs),
        ),
        item(
            "test_stalls",
            "Pauses of the computer",
            stalls(seen.longest_pause, seen.pauses),
        ),
    ];
    for d in &seen.drives {
        let folder = d.folder.display();
        items.push(item(
            &format!("test_drive_{folder}"),
            &format!("{} tracks to {folder}", seen.tracks),
            drive(d),
        ));
    }
    if seen.drives.len() < 2 {
        let none = warn(
            "There is only one copy of every take".into(),
            "Choose a backup folder on another drive in Settings, Storage",
        );
        items.push(item("test_backup", "Backup drive", none));
    }
    items.push(item(
        "test_memory",
        "Free memory",
        memory(seen.least_free_mb),
    ));
    items.push(item("test_swap", "Recorder's memory", swap(held)));

    let any = |s| items.iter().any(|i| i.status == s);
    let overall = [CheckStatus::Fail, CheckStatus::Warn]
        .into_iter()
        .find(|s| any(*s))
        .unwrap_or(CheckStatus::Pass);
    PreflightReport { overall, items }
}
