use super::*;
use crate::cart::cart_setup::TrackSetup;
use std::fs;

const NAME: &str = "LEAD ACTOR";

struct Desk(PathBuf);

impl Desk {
    fn new(tag: &str) -> Self {
        let base = std::env::temp_dir().join(format!("rr-nda-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        for d in ["pc", "main", "bak", "other"] {
            fs::create_dir_all(base.join(d)).expect("dir");
        }
        Self(base)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn settings(&self) -> PathBuf {
        self.at("pc").join("desktop-settings.json")
    }

    /// A cart that has been in use: two saves, so that the older copy has the name too.
    fn in_use(&self) -> AppSettings {
        let s = AppSettings {
            primary_dir: Some(self.at("main").display().to_string()),
            backup_dir: Some(self.at("bak").display().to_string()),
            audio_input_id: Some("Dante".into()),
            cart: Some(cart(NAME)),
            ..AppSettings::default()
        };
        let items = Items::from([("resonate.takeCues.v1".into(), NAME.into())]);
        for _ in 0..2 {
            safe_file::save(&self.settings(), &s).expect("save");
            safe_file::save(&self.at("pc").join(WINDOW_FILE), &items).expect("save");
        }
        s
    }

    fn start(&self) -> Here {
        Here::open(&app_settings::load_from(&self.settings()), &self.at("pc"))
    }

    fn on_the_computer(&self, what: &str) -> Vec<PathBuf> {
        let all = fs::read_dir(self.at("pc")).expect("dir").flatten();
        all.map(|f| f.path())
            .filter(|f| fs::read_to_string(f).is_ok_and(|s| s.contains(what)))
            .collect()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cart(name: &str) -> CartSetup {
    let track = TrackSetup {
        name: name.into(),
        ..TrackSetup::default()
    };
    CartSetup {
        tracks: vec![track],
        ..CartSetup::default()
    }
}

fn show(name: &str) -> ShowSettings {
    ShowSettings {
        cart: Some(cart(name)),
        window: Items::from([
            ("resonate.takeCues.v1".into(), name.into()),
            ("resonate.layout.v1".into(), "dark".into()),
        ]),
    }
}

fn folders(d: &Desk, main: &str) -> Vec<PathBuf> {
    vec![d.at(main), d.at("bak")]
}

#[test]
fn turned_on_nothing_of_the_show_is_left_on_the_computer() {
    let d = Desk::new("on");
    d.in_use();
    assert!(d.on_the_computer(NAME).len() > 2);
    move_to_drive(&d.settings(), show(NAME)).expect("on");
    assert_eq!(d.on_the_computer(NAME), Vec::<PathBuf>::new());
    // The next start finds all of it again, and what the computer still has to know.
    let s = app_settings::load_from(&d.settings());
    assert!(s.strict_nda && s.audio_input_id.is_some());
    let h = d.start();
    assert_eq!((h.show, h.problem), (show(NAME), None));
}

#[test]
fn turned_off_everything_is_back_on_the_computer() {
    let d = Desk::new("off");
    let before = d.in_use();
    move_to_drive(&d.settings(), show(NAME)).expect("on");
    move_to_computer(&d.settings(), show(NAME)).expect("off");
    assert_eq!(app_settings::load_from(&d.settings()), before);
    assert_eq!(d.start().show.window, show(NAME).window);
}

#[test]
fn a_drive_that_takes_nothing_leaves_all_as_it_was() {
    let d = Desk::new("refused");
    let before = d.in_use();
    fs::remove_dir_all(d.at("main")).expect("pulled");
    assert!(move_to_drive(&d.settings(), show(NAME)).is_err());
    assert_eq!(app_settings::load_from(&d.settings()), before);
    assert!(
        !d.at("main").exists(),
        "made a folder in place of the drive"
    );
}

#[test]
fn the_backup_has_the_settings_when_the_main_drive_is_gone() {
    let d = Desk::new("backup");
    d.in_use();
    move_to_drive(&d.settings(), show(NAME)).expect("on");
    fs::remove_dir_all(d.at("main")).expect("pulled");
    let h = d.start();
    assert_eq!((h.show.clone(), h.problem.clone()), (show(NAME), None));
    assert!(
        h.write().is_err(),
        "not told that the main copy is not saved"
    );
}

#[test]
fn a_drive_that_comes_late_is_not_overwritten_with_the_default_cart() {
    let d = Desk::new("late");
    d.in_use();
    move_to_drive(&d.settings(), show(NAME)).expect("on");
    for f in ["main", "bak"] {
        fs::rename(d.at(f), d.at(&format!("{f}-away"))).expect("pull");
    }
    let mut h = d.start();
    assert!(h.problem.is_some(), "not told");
    h.show.cart = Some(cart("BOOM 1"));
    for f in ["main", "bak"] {
        fs::rename(d.at(&format!("{f}-away")), d.at(f)).expect("plug in");
    }
    assert!(h.write().is_err(), "replaced the names of the show");
    let back = h.open_folder(folders(&d, "main"), cart("BOOM 1"));
    assert_eq!(back, Some(cart(NAME)));
    assert_eq!((h.show.clone(), h.write()), (show(NAME), Ok(())));
}

#[test]
fn each_drive_keeps_its_own_show() {
    let d = Desk::new("two");
    d.in_use();
    let mut h = move_to_drive(&d.settings(), show(NAME)).expect("on");
    // An empty drive: the cart goes on with its names, the cue points of the takes do not.
    assert_eq!(h.open_folder(folders(&d, "other"), cart("GUEST")), None);
    assert_eq!(h.rev, 1);
    assert_eq!(h.show.window.len(), 1);
    h.show.cart = Some(cart("GUEST"));
    h.write().expect("write");
    let back = h.open_folder(folders(&d, "main"), cart("GUEST"));
    assert_eq!((back, h.rev), (Some(cart(NAME)), 2));
    let first = fs::read_to_string(on_drive(&d.at("main"))).expect("read");
    assert!(!first.contains("GUEST"));
    // Only another backup: nothing to load.
    assert_eq!(h.open_folder(vec![d.at("main")], cart(NAME)), None);
    assert_eq!(h.rev, 2);
}
