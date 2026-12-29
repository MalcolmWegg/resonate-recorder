//! Finds an interface again after it was unplugged. Windows gives one that returns on another
//! USB socket a new name: "Line (UR22)" becomes "Line (2- UR22)". It is taken for the same one
//! only when nothing else could be meant: with two alike, sound would come from the wrong one.

use std::sync::{Mutex, PoisonError};

use super::devices::{device_ids, find_device, Need, OpenDevice};
use super::LiveAudioSession;
use crate::cart::engine_bridge::DesktopEngine;
use crate::system::error_log::note;
use crate::system::stay_alive;

/// An interface that is back under another name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renamed {
    pub input: bool,
    pub old: String,
    pub new: String,
}

static RENAMED: Mutex<Vec<Renamed>> = Mutex::new(Vec::new());

/// The screen and the settings follow what was renamed since the last call, so the next start
/// finds the interface as well. (An output that is on has its new name already.)
pub fn follow_new_names(engine: &Mutex<DesktopEngine>) {
    let renamed = std::mem::take(&mut *RENAMED.lock().unwrap_or_else(PoisonError::into_inner));
    for r in renamed {
        note(&format!("{} is now called {}", r.old, r.new));
        {
            let mut g = stay_alive::lock(engine);
            r.apply(&mut g.audio);
            g.bump_state_rev();
        }
        // A failed save shows as a banner of its own.
        let _ = crate::system::app_settings::update(|s| {
            let id = if r.input {
                &mut s.audio_input_id
            } else {
                &mut s.audio_output_id
            };
            if id.as_ref() == Some(&r.old) {
                *id = Some(r.new.clone());
            }
        });
    }
}

impl Renamed {
    /// Something else may have been chosen meanwhile; that stays.
    fn apply(&self, audio: &mut LiveAudioSession) {
        if !self.input {
            if audio.active_output_id == self.old {
                audio.active_output_id = self.new.clone();
            }
        } else if audio.active_input_id == self.old {
            audio.active_input_id = self.new.clone();
            audio.status_message = audio.status_message.replace(&self.old, &self.new);
        }
    }
}

/// The name without the number Windows puts in front of an interface it sees as another one.
fn plain(id: &str) -> String {
    if let Some((endpoint, interface)) = id.split_once(" (") {
        if let Some((number, name)) = interface.split_once("- ") {
            if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) {
                return format!("{endpoint} ({name}");
            }
        }
    }
    id.to_owned()
}

/// Those of `ids` that are `id` or the same model.
fn alike<'a>(ids: &'a [String], id: &str) -> Vec<&'a String> {
    let wanted = plain(id);
    ids.iter().filter(|i| plain(i) == wanted).collect()
}

/// `id` is there, and no second one of the same model.
pub(super) fn is_alone(ids: &[String], id: &str) -> bool {
    cfg!(windows) && alike(ids, id).len() == 1
}

/// The device a stream belongs to, for as long as the operator wants that stream.
pub(crate) struct Comeback {
    pub id: String,
    input: bool,
    need: Need,
    /// Never seen together with another of its model.
    alone: bool,
}

impl Comeback {
    pub fn new(id: &str, input: bool, need: Need, dev: &OpenDevice) -> Self {
        Self {
            need,
            id: id.to_owned(),
            input,
            alone: dev.alone,
        }
    }

    /// It has just stopped. One of the same model that is there now is another one.
    pub fn gone(&mut self) {
        if self.alone {
            self.gone_from(&device_ids(self.input));
        }
    }

    fn gone_from(&mut self, ids: &[String]) {
        self.alone &= alike(ids, &self.id).iter().all(|i| **i == self.id);
    }

    /// The name it has now, if that is another one.
    fn new_name(&self, ids: &[String]) -> Option<String> {
        match alike(ids, &self.id)[..] {
            [one] if self.alone && *one != self.id => Some(one.clone()),
            _ => None,
        }
    }

    /// Look for it afresh, under a new name too.
    pub fn find(&mut self) -> Result<OpenDevice, String> {
        if self.alone {
            if let Some(new) = self.new_name(&device_ids(self.input)) {
                let dev = find_device(&new, self.input, self.need)?;
                let old = std::mem::replace(&mut self.id, new.clone());
                RENAMED
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(Renamed {
                        input: self.input,
                        old,
                        new,
                    });
                return Ok(dev);
            }
        }
        find_device(&self.id, self.input, self.need)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    fn line() -> Comeback {
        Comeback {
            id: "Line (UR22)".into(),
            input: true,
            need: Need::default(),
            alone: true,
        }
    }

    #[test]
    fn an_interface_on_another_socket_is_found_under_its_new_name() {
        let mut c = line();
        c.gone_from(&ids(&["Mic (Realtek)"]));
        assert_eq!(c.new_name(&ids(&["Mic (Realtek)"])), None);
        let back = ids(&["Mic (Realtek)", "Line (2- UR22)"]);
        assert_eq!(c.new_name(&back).as_deref(), Some("Line (2- UR22)"));
        c.id = "Line (2- UR22)".into();
        let again = c.new_name(&ids(&["Line (3- UR22)"]));
        assert_eq!(again.as_deref(), Some("Line (3- UR22)"));
        assert_eq!(
            c.new_name(&ids(&["Line (UR22)"])).as_deref(),
            Some("Line (UR22)")
        );
    }

    #[test]
    fn the_screen_follows_the_new_name_unless_something_else_was_chosen() {
        let mut audio = LiveAudioSession::new(2);
        audio.active_input_id = "Line (UR22)".into();
        audio.active_output_id = "Speakers (Realtek)".into();
        audio.status_message = "LIVE: Line (UR22) (2ch @ 48000 Hz)".into();
        let renamed = |input, old: &str, new: &str| Renamed {
            input,
            old: old.into(),
            new: new.into(),
        };
        renamed(true, "Line (UR22)", "Line (2- UR22)").apply(&mut audio);
        renamed(false, "Speakers (UR22)", "Speakers (2- UR22)").apply(&mut audio);
        assert_eq!(audio.active_input_id, "Line (2- UR22)");
        assert_eq!(audio.active_output_id, "Speakers (Realtek)");
        assert_eq!(
            audio.status_message,
            "LIVE: Line (2- UR22) (2ch @ 48000 Hz)"
        );
    }

    #[test]
    fn another_interface_of_the_same_model_is_never_taken_for_it() {
        let mut c = line();
        c.gone_from(&ids(&["Line (2- UR22)"]));
        assert_eq!(
            c.new_name(&ids(&["Line (2- UR22)"])),
            None,
            "it was there before"
        );
        assert_eq!(
            line().new_name(&ids(&["Line (2- UR22)", "Line (3- UR22)"])),
            None
        );
        assert_eq!(
            line().new_name(&ids(&["Mic (2- UR22)", "Line (UR24)"])),
            None
        );
        assert!(!is_alone(
            &ids(&["Line (UR22)", "Line (2- UR22)"]),
            "Line (UR22)"
        ));
        let own = "Line (UR22 2- mk2)";
        assert_eq!(
            plain(own),
            own,
            "a number inside the maker's own name stays"
        );
    }
}
