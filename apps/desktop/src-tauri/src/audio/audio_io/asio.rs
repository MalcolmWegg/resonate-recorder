//! ASIO devices, listed next to the normal Windows ones (Windows builds with `--features asio`).
//!
//! A driver runs inside the program that loads it. So each runs in a process of its own
//! (`asio_host`): one that crashes or hangs costs a second of sound, not the recorder. ASIO
//! gives a device to one user only, so recording, HW OUT and playback share that process
//! ([`Lease`]); it ends when the last of them lets go. What to start is decided in `asio_plan`.

use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::asio_driver;
use super::asio_link::{clock, Event, Link, Mapping, NoStart};
use super::asio_plan::{Lost, Plan, Runs, Wish};
use super::asio_pump::{Gone, Play, Pump, Record, Users, Wrong};
use super::asio_ring::{Format, RecorderEnd};
use super::asio_watch::{Quiet, Restarts, LOOK};
use super::devices::{AudioDeviceDto, Need};
use super::driver_trial::{self, may_load, Look, Trial};
use super::pro_audio::ProAudio;
use crate::system::error_log::{note, note_error};

pub use super::asio_link::FLAG as HOST_FLAG;
pub use super::open_gate::ASIO_PREFIX as PREFIX;
/// Starts this program to try out one driver and nothing else.
pub const FLAG: &str = "--try-asio-driver";
/// A sound driver that needs longer to say what it has is not fit for a recording.
const LIMIT: Duration = Duration::from_secs(8);
/// The one that is about to be used gets longer: right after its start a computer is busy.
const WANTED_LIMIT: Duration = Duration::from_secs(20);
/// Every list would wait for one that never answers.
const REST: Duration = Duration::from_secs(60);
/// Input and output are listed right after each other: one trial does for both.
const FRESH: Duration = Duration::from_secs(5);
/// How long to wait for someone else to let go of a driver.
const LET_GO: Duration = Duration::from_secs(2);

/// The driver in use.
struct Session {
    id: u64,
    runs: Runs,
    fmt: Format,
    users: Arc<Users>,
    leases: usize,
    since: Instant,
    stop: Arc<AtomicBool>,
    /// Gives the time at which the driver ended by itself.
    pump: JoinHandle<Option<Instant>>,
}

#[derive(Default)]
struct State {
    /// Every driver as it did in its trial, in the order Windows gives them.
    drivers: Vec<(String, Trial)>,
    tried: Option<Instant>,
    /// When a driver last did not answer.
    silent: Option<Instant>,
    session: Option<Session>,
    sessions: u64,
    lost: Lost,
    restarts: Restarts,
}

/// Held while a driver is being tried or started, so that there is only ever one.
fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

impl State {
    /// Try the drivers again, unless one is in use or awaited: that would disturb it. If one is
    /// `wanted`, only that one and those not known yet.
    fn refresh(&mut self, wanted: Option<&str>) {
        self.tidy();
        let hung = |(n, t): &(String, Trial)| Some(n.as_str()) == wanted && *t == Trial::Hangs;
        let once_more = self.drivers.iter().any(hung);
        if (self.tried.is_some_and(|t| t.elapsed() < FRESH) && !once_more)
            || self.session.is_some()
            || self.lost.awaited(Instant::now())
        {
            return;
        }
        // On a thread of its own, because it sets up COM for the thread it runs on.
        let names = std::thread::spawn(|| asio_sys::Asio::new().driver_names());
        let names = names.join().unwrap_or_default();
        let before = std::mem::take(&mut self.drivers);
        let rested = self.silent.is_none_or(|t| t.elapsed() > REST);
        self.drivers = names
            .into_iter()
            .map(|name| {
                let how = match wanted {
                    Some(w) if w == name => Look::Wanted,
                    Some(_) => Look::NotAsked,
                    None => Look::AtAll { rested },
                };
                let known = before
                    .iter()
                    .find(|(n, t)| *n == name && !t.is_tried_again(how))
                    .map(|(_, t)| t.clone());
                let limit = if how == Look::Wanted {
                    WANTED_LIMIT
                } else {
                    LIMIT
                };
                let trial = known.unwrap_or_else(|| try_out(&name, limit));
                (name, trial)
            })
            .collect();
        self.tried = Some(Instant::now());
        if self.drivers.iter().any(|(_, t)| *t == Trial::Hangs) && (rested || once_more) {
            self.silent = self.tried;
        }
    }

    /// Forget a driver that has ended by itself, but not who used it.
    fn tidy(&mut self) {
        let Some(s) = self.session.take_if(|s| s.users.have_ended()) else {
            return;
        };
        let now = Instant::now();
        let died = s.pump.join().ok().flatten().unwrap_or(now);
        self.restarts
            .died(died.saturating_duration_since(s.since), now);
        self.lost.ended(&s.runs, now);
    }

    /// End the driver in use. Whoever still uses it hears `why`.
    fn end(&mut self, why: &str) {
        if let Some(s) = self.session.take() {
            s.stop.store(true, Ordering::Release);
            let _ = s.pump.join();
            s.users.end(why);
        }
    }

    fn start(&mut self, wish: Wish) -> Result<(), String> {
        if let Some(wait) = self.restarts.wait(Instant::now()) {
            std::thread::sleep(wait);
        }
        let mut wish = self.lost.complete(wish, Instant::now());
        let mut one_way = false;
        let started = match Link::start(&wish) {
            // Better the recording alone than nothing.
            Err(e) if wish.input && wish.output && !matches!(e, NoStart::TooSlow) => {
                note_error(&format!("ASIO {wish:?}"), e.why());
                (wish.output, one_way) = (false, true);
                Link::start(&wish)
            }
            other => other,
        };
        let (link, fmt, mem) = started.map_err(|e| {
            if !matches!(e, NoStart::Refused(_)) {
                self.restarts.died(Duration::ZERO, Instant::now());
            }
            format!("ASIO driver {}: {}", wish.name, e.why())
        })?;
        note(&format!("ASIO driver {} runs: {fmt:?}", wish.name));
        self.lost.is_back();
        self.sessions += 1;
        let (users, stop) = (Arc::<Users>::default(), Arc::<AtomicBool>::default());
        let (theirs, stopped) = (Arc::clone(&users), Arc::clone(&stop));
        self.session = Some(Session {
            id: self.sessions,
            runs: Runs {
                wish,
                rate: fmt.rate,
                one_way,
                records: false,
            },
            fmt,
            users,
            leases: 0,
            since: Instant::now(),
            stop,
            pump: std::thread::spawn(move || serve(link, fmt, mem, theirs, &stopped)),
        });
        Ok(())
    }
}

/// Carries the sound for as long as the driver's process lives.
fn serve(
    mut link: Link,
    fmt: Format,
    mem: Mapping,
    users: Arc<Users>,
    stop: &AtomicBool,
) -> Option<Instant> {
    let mut priority = ProAudio::default();
    priority.raise();
    let mut quiet = Quiet::new(fmt.block_time());
    let mut pump = RecorderEnd::new(mem, fmt).map(|end| Pump::new(end, fmt, Arc::clone(&users)));
    let why = loop {
        let ended = link.wait(LOOK) == Event::Ended;
        if stop.load(Ordering::Acquire) {
            link.end();
            return None;
        }
        if users.want_it_again() {
            link.end();
            break "it was restarted by hand".to_owned();
        }
        // Also after the end: what the driver has delivered is still there.
        match pump.as_mut().map(|p| p.turn(clock)) {
            Some(Ok(_)) if ended => break link.last_words(),
            Some(Ok(came)) if quiet.hangs(came) => {
                break "the ASIO driver does not deliver any more".to_owned()
            }
            Some(Ok(_)) => {}
            Some(Err(wrong @ (Wrong::OutOfStep | Wrong::Rate))) => {
                // It still answers: let it put its interface in order.
                link.end();
                break match wrong {
                    Wrong::Rate => "the interface changed its sample rate",
                    _ => "the ASIO driver was out of step",
                }
                .to_owned();
            }
            _ => break "the ASIO driver has damaged its memory".to_owned(),
        }
    };
    let at = Instant::now();
    note_error("ASIO driver ended", &why);
    link.kill();
    users.end(&why);
    Some(at)
}

fn try_out(name: &str, limit: Duration) -> Trial {
    use std::os::windows::process::CommandExt;
    let Ok(me) = std::env::current_exe() else {
        return Trial::NotThere;
    };
    let mut cmd = std::process::Command::new(me);
    // CREATE_NO_WINDOW
    cmd.args([FLAG, name]).creation_flags(0x0800_0000);
    let trial = driver_trial::try_driver(cmd, limit);
    note(&format!("ASIO driver {name}: {trial:?}"));
    trial
}

/// The other side of [`try_out`]: what this program does when it is started with the flag.
pub fn on_trial(name: &str) -> String {
    asio_driver::crash_quietly();
    driver_trial::answer(asio_driver::look_at(name).as_ref())
}

/// The use of a driver, which keeps running until the last one is dropped.
pub struct Lease {
    session: u64,
    users: Arc<Users>,
    pub fmt: Format,
}

impl Lease {
    /// `work` gets all sound from now on, until what this returns is dropped.
    pub fn record(&self, work: Record, gone: Gone) -> Box<dyn Any> {
        self.until_dropped(self.users.record(work, gone))
    }

    pub fn play(&self, work: Play, gone: Gone) -> Box<dyn Any> {
        self.until_dropped(self.users.play(work, gone))
    }

    fn until_dropped(&self, id: u64) -> Box<dyn Any> {
        Box::new(Joined {
            users: Arc::clone(&self.users),
            id,
        })
    }
}

struct Joined {
    users: Arc<Users>,
    id: u64,
}

impl Drop for Joined {
    fn drop(&mut self) {
        self.users.leave(self.id);
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut state = state();
        // One that ended by itself has to be remembered before it is forgotten.
        state.tidy();
        if let Some(s) = state.session.as_mut().filter(|s| s.id == self.session) {
            s.leases -= 1;
            if s.leases == 0 {
                state.end("it was closed");
            }
        }
    }
}

/// `try_them`: find out first how they are now.
pub fn list(input: bool, try_them: bool) -> Vec<AudioDeviceDto> {
    let mut state = state();
    if try_them {
        state.refresh(None);
    }
    let ready = state.drivers.iter().filter_map(|(name, trial)| {
        let Trial::Works(f) = trial else { return None };
        let channels = if input { f.inputs } else { f.outputs };
        (f.readable && channels > 0).then(|| AudioDeviceDto {
            id: format!("{PREFIX}{name}"),
            name: format!("{PREFIX}{name}"),
            channels,
            sample_rate: f.sample_rate,
            is_default: false,
            backend: "Asio".to_owned(),
        })
    });
    ready.collect()
}

/// Start the driver in use again, for everyone who uses it. False when there is none.
pub fn start_again() -> bool {
    let mut state = state();
    state.tidy();
    let users = state.session.as_ref().map(|s| &s.users);
    users.inspect(|u| u.start_again()).is_some()
}

/// What is wrong with the drivers that are not in the list.
pub fn problems() -> Vec<String> {
    let state = state();
    let all = state.drivers.iter();
    all.filter_map(|(name, trial)| trial.problem(name))
        .collect()
}

/// Try the driver before it is needed: this may take longer than opening may.
pub fn prepare(id: &str) {
    if let Some(name) = id.strip_prefix(PREFIX) {
        state().refresh(Some(name));
    }
}

/// Use the device `id` (with [`PREFIX`]). `Err` when another ASIO device is in use.
pub fn open(id: &str, input: bool, need: Need) -> Result<Lease, String> {
    let name = id.strip_prefix(PREFIX).unwrap_or(id);
    let until = Instant::now() + LET_GO;
    loop {
        let mut state = state();
        state.tidy();
        if state.drivers.is_empty() {
            state.refresh(Some(name));
        }
        may_load(&state.drivers, name)?;
        let plan = state.session.as_ref().map(|s| {
            let runs = Runs {
                records: s.users.records(),
                ..s.runs.clone()
            };
            runs.plan(name, input, need)
        });
        match plan {
            Some(Plan::Join) => {}
            None => state.start(Wish::new(name, input, need))?,
            Some(Plan::Again(wish)) => {
                state.end("it is started again");
                state.start(wish)?;
            }
            Some(Plan::OneWay) => return Err(ONE_WAY.to_owned()),
            Some(Plan::Wait) if Instant::now() < until => {
                drop(state);
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            Some(Plan::Wait) => return Err(TAKEN.to_owned()),
        }
        let s = state.session.as_mut().ok_or(TAKEN)?;
        let channels = if input { s.fmt.ins } else { s.fmt.outs };
        if channels > 0 {
            s.leases += 1;
            return Ok(Lease {
                session: s.id,
                users: Arc::clone(&s.users),
                fmt: s.fmt,
            });
        }
        let one_way = s.runs.one_way;
        if s.leases == 0 {
            state.end("nobody uses it");
        }
        return Err(if one_way { ONE_WAY } else { NO_CHANNELS }.to_owned());
    }
}

const TAKEN: &str =
    "Only one ASIO device can be used at a time: pick the same one for input and output";
const ONE_WAY: &str = "This ASIO driver does not run its inputs and outputs together";
const NO_CHANNELS: &str = "This ASIO device has no channels in that direction";
