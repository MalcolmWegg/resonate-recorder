//! What can tell something about the show: the cart with its track names, and what the screens
//! remember (cue points, pen marks, name templates). Normally it is kept on this computer. In
//! STRICT NDA mode it is kept in `.resonate/config` on the recording drive and on the backup,
//! and nothing of it on this computer.
//!
//! This computer still knows the folders, the interface and the timecode mode: without them it
//! could not find the drive.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use rr_storage::RuntimeMode;
use serde::{Deserialize, Serialize};

use crate::cart::cart_setup::CartSetup;
use crate::system::app_settings::{self, AppSettings};
use crate::system::safe_file;
use crate::takes::persistence_bridge::save_later;

const SHOW_FILE: &str = "show-settings.json";
const WINDOW_FILE: &str = "window-items.json";
/// These belong to the takes and sides of one show and do not go along to an empty drive.
const OF_ONE_SHOW: [&str; 4] = [
    "resonate.snapshots.v1",
    "resonate.takeCues.v1",
    "resonate.sides.markup.v1",
    "resonate.songs.v1",
];

/// What the screens remember, as they wrote it.
pub type Items = BTreeMap<String, String>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ShowSettings {
    pub cart: Option<CartSetup>,
    pub window: Items,
}

#[derive(Debug, Clone, PartialEq)]
enum Place {
    /// The settings folder. The cart is in the settings file there.
    Computer(PathBuf),
    /// The recording folders, main first.
    Drive(Vec<PathBuf>),
}

/// The settings of the show as they are now. Whatever is on the disk follows them.
#[derive(Debug, Clone)]
struct Here {
    show: ShowSettings,
    place: Place,
    /// `false`: the drive was not there, so nobody knows what is on it. It must not be replaced.
    known: bool,
    /// The screens have not written anything yet.
    no_items: bool,
    /// Goes up when another drive brings other settings.
    rev: u32,
    /// What the operator should know about the start.
    problem: Option<String>,
    error: Option<String>,
}

static HERE: Mutex<Option<Here>> = Mutex::new(None);
static QUEUED: AtomicBool = AtomicBool::new(false);

fn on_drive(folder: &Path) -> PathBuf {
    rr_storage::resolve_runtime_paths(Path::new(""), Some(folder), true)
        .config_dir
        .join(SHOW_FILE)
}

fn folders_of(s: &AppSettings) -> Vec<PathBuf> {
    let both = s.primary_dir.iter().chain(&s.backup_dir);
    both.map(PathBuf::from).collect()
}

impl Here {
    /// As found at the start.
    fn open(settings: &AppSettings, config_dir: &Path) -> Self {
        let mut here = Self {
            show: ShowSettings::default(),
            place: Place::Computer(config_dir.to_path_buf()),
            known: true,
            no_items: false,
            rev: 0,
            problem: None,
            error: None,
        };
        if !settings.strict_nda {
            let items = safe_file::read_either(&config_dir.join(WINDOW_FILE));
            here.no_items = items.is_none();
            here.show.window = items.unwrap_or_default();
            return here;
        }
        let folders = folders_of(settings);
        let main = folders.first().cloned().unwrap_or_default();
        let found = folders
            .iter()
            .find_map(|f| safe_file::read_either::<ShowSettings>(&on_drive(f)));
        if let Some(show) = found {
            here.show = show;
        } else {
            here.known = main.is_dir();
            let at = main.display();
            here.problem = Some(if !here.known {
                format!("STRICT NDA: this show's track names and patch are on {at}, which is not connected. The cart starts with the default ones. Connect the drive and start again, or pick its folder in Settings, Storage")
            } else if safe_file::is_there(&on_drive(&main)) {
                format!("STRICT NDA: the settings on {at} are DAMAGED. Track names and patch are the default ones. Set them again before you roll")
            } else {
                format!("STRICT NDA: no track names and patch on {at} yet. The cart starts with the default ones")
            });
        }
        here.place = Place::Drive(folders);
        here
    }

    fn write(&self) -> Result<(), String> {
        let folders = match &self.place {
            Place::Computer(dir) => {
                return safe_file::save(&dir.join(WINDOW_FILE), &self.show.window)
            }
            Place::Drive(folders) => folders,
        };
        if !self.known {
            return Err("the drive with this show's settings is not connected".to_owned());
        }
        let mut done = Err("no recording folder is set".to_owned());
        for (i, folder) in folders.iter().enumerate() {
            // A drive that is away must not turn into a folder on this computer.
            let one = if folder.is_dir() {
                safe_file::save(&on_drive(folder), &self.show)
            } else {
                Err(format!("{} is not connected", folder.display()))
            };
            // The backup says elsewhere that it is away. The main copy is what counts.
            if i == 0 {
                done = one;
            }
        }
        done
    }

    /// Other recording folders are used from now on. If there are settings of a show, they are
    /// used from now on, and the cart is given back.
    fn open_folder(&mut self, folders: Vec<PathBuf>, now: CartSetup) -> Option<CartSetup> {
        let Place::Drive(before) = &self.place else {
            return None;
        };
        let same = before.first() == folders.first();
        let main = folders.first().cloned().unwrap_or_default();
        self.place = Place::Drive(folders);
        if same && self.known {
            return None;
        }
        self.known = true;
        self.problem = None;
        self.rev += 1;
        if let Some(show) = safe_file::read_either::<ShowSettings>(&on_drive(&main)) {
            self.show = show;
            return self.show.cart.clone();
        }
        self.show.cart = Some(now);
        self.show
            .window
            .retain(|k, _| !OF_ONE_SHOW.contains(&k.as_str()));
        None
    }
}

/// Move everything onto the recording drive, and only then off this computer.
fn move_to_drive(settings_path: &Path, show: ShowSettings) -> Result<Here, String> {
    let mut s = app_settings::load_from(settings_path);
    let folders = folders_of(&s);
    let main = folders.first().cloned().unwrap_or_default();
    let config_dir = settings_path.parent().unwrap_or(Path::new(""));
    let here = Here {
        show,
        place: Place::Drive(folders),
        known: true,
        no_items: false,
        rev: 0,
        problem: None,
        error: None,
    };
    here.write()?;
    if safe_file::read::<ShowSettings>(&on_drive(&main)).as_ref() != Some(&here.show) {
        return Err(format!("the settings did not arrive on {}", main.display()));
    }
    s.cart = None;
    s.strict_nda = true;
    safe_file::save(settings_path, &s)?;
    // The copy from one save earlier still has the names.
    safe_file::remove(&config_dir.join(WINDOW_FILE))?;
    std::fs::remove_file(safe_file::older(settings_path))
        .map_err(|e| format!("remove the older settings: {e}"))?;
    safe_file::save(settings_path, &s)?;
    Ok(here)
}

/// Back onto this computer. The copy on the drive stays with the show.
fn move_to_computer(settings_path: &Path, show: ShowSettings) -> Result<Here, String> {
    let mut s = app_settings::load_from(settings_path);
    let config_dir = settings_path.parent().unwrap_or(Path::new(""));
    s.cart = show.cart;
    s.strict_nda = false;
    let mut here = Here::open(&s, config_dir);
    here.show.window = show.window;
    here.no_items = false;
    here.write()?;
    safe_file::save(settings_path, &s)?;
    Ok(here)
}

fn here() -> MutexGuard<'static, Option<Here>> {
    let mut h = HERE.lock().unwrap_or_else(PoisonError::into_inner);
    h.get_or_insert_with(|| {
        let path = app_settings::settings_path();
        let dir = path.parent().unwrap_or(Path::new(""));
        Here::open(&app_settings::load_from(&path), dir)
    });
    h
}

fn ask<T: Default>(what: impl FnOnce(&mut Here) -> T) -> T {
    here().as_mut().map(what).unwrap_or_default()
}

/// Off the calling thread: a recording drive may take long, or never answer.
fn save_soon() {
    if QUEUED.swap(true, Ordering::AcqRel) {
        return;
    }
    save_later(|| {
        QUEUED.store(false, Ordering::Release);
        let Some(now) = here().clone() else { return };
        let done = now.write();
        ask(|h| h.error = done.err());
    });
}

/// Every second, for as long as the last save has failed.
pub fn try_again() {
    if ask(|h| h.error.is_some()) {
        save_soon();
    }
}

pub fn problem() -> Option<String> {
    ask(|h| h.problem.clone())
}

pub fn error() -> Option<String> {
    ask(|h| h.error.clone())
}

pub fn rev() -> u32 {
    ask(|h| h.rev)
}

/// The cart as it is kept on the drive.
pub fn cart() -> Option<CartSetup> {
    ask(|h| h.show.cart.clone())
}

pub fn keep_cart(cart: Option<CartSetup>) {
    let new = ask(|h| {
        let new = h.show.cart != cart;
        h.show.cart = cart;
        new
    });
    if new {
        save_soon();
    }
}

/// `(rev, items, the screens have never written any)`.
pub fn items() -> (u32, Items, bool) {
    ask(|h| (h.rev, h.show.window.clone(), h.no_items))
}

/// `rev` is the one the screen got its items with: it may still show another show's.
pub fn keep_items(rev: u32, new: Items) -> bool {
    let taken = ask(|h| {
        if h.rev != rev {
            return false;
        }
        h.no_items = false;
        h.show.window.extend(new);
        true
    });
    if taken {
        save_soon();
    }
    taken
}

/// Other recording folders are in use. See [`Here::open_folder`].
pub fn open_folder(folders: Vec<PathBuf>, now: CartSetup) -> Option<CartSetup> {
    let cart = ask(|h| h.open_folder(folders, now));
    save_soon();
    cart
}

/// Turn STRICT NDA mode on or off. `cart` is the cart as it is right now.
pub fn set_strict(on: bool, cart: CartSetup) -> Result<(), String> {
    let _guard = app_settings::lock();
    let mut h = here();
    let Some(now) = h.as_mut() else { return Ok(()) };
    if on == matches!(now.place, Place::Drive(_)) {
        return Ok(());
    }
    let show = ShowSettings {
        cart: Some(cart),
        window: now.show.window.clone(),
    };
    let path = app_settings::settings_path();
    let rev = now.rev;
    *now = if on {
        move_to_drive(&path, show)?
    } else {
        move_to_computer(&path, show)?
    };
    now.rev = rev;
    Ok(())
}

/// The settings folders that can be reached now, the main one first.
pub fn config_dirs() -> Vec<PathBuf> {
    ask(|h| match &h.place {
        Place::Computer(dir) => vec![dir.clone()],
        Place::Drive(folders) => on_drives(folders),
    })
}

/// The same after STRICT NDA mode has been turned on or off.
pub fn config_dirs_if(strict: bool) -> Vec<PathBuf> {
    if strict {
        return on_drives(&folders_of(&app_settings::load()));
    }
    let settings = app_settings::settings_path();
    settings.parent().map(PathBuf::from).into_iter().collect()
}

fn on_drives(folders: &[PathBuf]) -> Vec<PathBuf> {
    let there = folders.iter().filter(|f| f.is_dir());
    there
        .filter_map(|f| on_drive(f).parent().map(PathBuf::from))
        .collect()
}

/// Both on one drive: then the recordings stay on this computer, too.
pub fn is_on_this_computer(folder: &Path) -> bool {
    let paths = rr_storage::resolve_current_exe_paths(None, false);
    let mount = crate::drives::roll_delivery::mount_of;
    paths.mode == RuntimeMode::Installed
        && mount(folder).is_some_and(|m| Some(m) == mount(&paths.root_dir))
}

#[cfg(test)]
#[path = "show_settings_tests.rs"]
mod tests;
