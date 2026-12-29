use std::fs;

use super::work::Worker;
use super::*;
use crate::system::stay_alive::lock;

struct Cart {
    shared: Arc<Mutex<DesktopEngine>>,
    base: PathBuf,
    worker: Worker,
}

impl Drop for Cart {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn cart(tag: &str) -> Cart {
    let base = std::env::temp_dir().join(format!("rr-third-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let mut e = DesktopEngine::new();
    e.allow_offline_record = true;
    let folder = |name: &str| base.join(name).display().to_string();
    e.set_storage_paths(folder("Show"), Some(folder("backup")))
        .expect("folder");
    Cart {
        shared: Arc::new(Mutex::new(e)),
        base,
        worker: Worker::default(),
    }
}

/// Files below `dir`, sorted, without what only the copy or only the main drive has.
fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut all = Vec::new();
    for (f, _) in book::files_in(dir).expect("there") {
        let bytes = fs::read(f.split('/').fold(dir.to_path_buf(), |at, n| at.join(n)));
        all.push((f, bytes.expect("read")));
    }
    all
}

impl Cart {
    fn take(&self) {
        let id = {
            let mut e = lock(&self.shared);
            e.start_record().expect("roll");
            let armed = |t: &&crate::cart::types::TrackDto| t.armed && !t.ltc_channel;
            let n = e.state.tracks.iter().filter(armed).count();
            e.recorder.try_push_frames(vec![0.25; 4_800 * n]);
            e.stop_record().expect("stop");
            e.state.takes[0].id.clone()
        };
        crate::takes::take_verify::spawn_take_verification(Arc::clone(&self.shared), id);
        for _ in 0..3000 {
            if lock(&self.shared).state.takes[0].sha256.is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it was never read back");
    }

    fn at(&self, name: &str) -> PathBuf {
        self.base.join(name)
    }

    fn round(&mut self) -> ThirdDto {
        crate::takes::persistence_bridge::finish_saving(Duration::from_secs(5));
        self.worker.round(&self.shared);
        lock(&self.shared).copies.third.show.clone()
    }

    fn order(&mut self, order: Order) -> ThirdDto {
        lock(&self.shared).order_third(order).expect("order");
        self.round()
    }

    fn use_nas(&mut self) -> ThirdDto {
        let dir = self.at("nas").display().to_string();
        self.order(Order::Use { dir })
    }

    fn banner(&self) -> Option<String> {
        let g = lock(&self.shared);
        let b = g.state.banners.iter().find(|b| b.code == BANNER_THIRD)?;
        Some(b.message.clone())
    }

    fn is_the_same(&self) {
        assert_eq!(files(&self.at("Show")), files(&self.at("nas/Show")));
    }
}

#[test]
fn the_third_drive_gets_all_of_the_folder_and_stays_the_same_as_it() {
    let mut c = cart("all");
    assert_eq!(c.round().state, "OFF");
    c.take();
    let folder = c.at("Show");
    fs::create_dir_all(folder.join("Reports")).expect("dir");
    fs::write(folder.join("Reports/Day 1.pdf"), "report").expect("report");
    let show = c.use_nas();
    assert_eq!((show.state, show.on_it, show.waiting), ("READY", 1, 0));
    assert_eq!((show.problems.len(), c.banner()), (0, None));
    c.is_the_same();
    assert!(files(&folder)
        .iter()
        .any(|(f, _)| f.ends_with(".WAV") || f.ends_with(".wav")));

    // The next take, and a report that was written again.
    c.take();
    fs::write(folder.join("Reports/Day 1.pdf"), "a longer report").expect("report");
    let show = c.order(Order::Again);
    assert_eq!((show.on_it, show.waiting), (2, 0));
    c.is_the_same();
    // Nothing of what it is made with is left.
    assert!(!c
        .at("nas/Show")
        .join(crate::drives::cards::INCOMING)
        .exists());

    // Not chosen any more: it stays as it is.
    assert_eq!(c.order(Order::Off).state, "OFF");
    c.take();
    assert_eq!(c.round().state, "OFF");
    let wavs = |dir: &str| {
        files(&c.at(dir))
            .iter()
            .filter(|(f, _)| f.to_lowercase().ends_with(".wav"))
            .count()
    };
    assert_eq!((wavs("Show"), wavs("nas/Show")), (3, 2));
}

#[test]
fn a_take_that_was_edited_or_renamed_is_changed_on_the_third_drive_too() {
    let mut c = cart("edit");
    c.take();
    c.use_nas();
    let (id, old) = {
        let g = lock(&c.shared);
        (
            g.state.takes[0].id.clone(),
            g.state.takes[0].filename.clone(),
        )
    };
    // As an edit leaves it: another content, another name, another checksum.
    {
        let mut g = lock(&c.shared);
        let t = &mut g.state.takes[0];
        let from = PathBuf::from(t.file_path.clone().expect("file"));
        let to = from.with_file_name("EDITED.WAV");
        let mut bytes = fs::read(&from).expect("read");
        bytes.extend_from_slice(b"note1234");
        fs::write(&to, bytes).expect("write");
        let sum = rr_storage::hash_file_while(&to, &mut || true).expect("sum");
        fs::remove_file(&from).expect("old");
        t.filename = "EDITED.WAV".into();
        t.sha256 = Some(sum.sha256_hex);
        t.file_path = Some(to.display().to_string());
        assert_eq!(t.id, id);
    }
    let show = c.order(Order::Again);
    assert_eq!((show.on_it, show.problems), (1, vec![]));
    let there = files(&c.at("nas/Show"));
    assert!(there.iter().any(|(f, _)| f.ends_with("EDITED.WAV")));
    assert!(
        !there.iter().any(|(f, _)| f.ends_with(&old)),
        "two of one take"
    );
}

#[test]
fn a_drive_that_is_away_is_said_and_never_made_on_the_computers_own_drive() {
    let mut c = cart("away");
    c.take();
    c.use_nas();
    fs::rename(c.at("nas"), c.at("unplugged")).expect("away");
    // What is left of a network drive that is not connected.
    fs::create_dir_all(c.at("nas")).expect("empty");
    c.take();
    let show = c.round();
    assert_eq!((show.state, show.on_it, show.waiting), ("AWAY", 1, 1));
    assert_eq!(
        c.banner().as_deref(),
        Some("THIRD DRIVE IS NOT THERE. 1 take is not on it")
    );
    assert_eq!(fs::read_dir(c.at("nas")).expect("dir").count(), 0);

    // Back again, and somebody has deleted a take there.
    fs::remove_dir(c.at("nas")).expect("empty");
    fs::rename(c.at("unplugged"), c.at("nas")).expect("back");
    let there = files(&c.at("nas/Show"));
    let wav = there
        .iter()
        .find(|(f, _)| f.to_lowercase().ends_with(".wav"));
    fs::remove_file(c.at("nas/Show").join(&wav.expect("take").0)).expect("deleted");
    let show = c.order(Order::Again);
    assert_eq!((show.state, show.on_it, show.waiting), ("READY", 2, 0));
    assert_eq!(c.banner(), None);
    c.is_the_same();
}

#[test]
fn nothing_of_anybody_else_is_written_over() {
    let mut c = cart("other");
    c.take();
    // Another cart has a folder of the same name there, and a take of the same name.
    let theirs = c.at("nas/Show");
    fs::create_dir_all(&theirs).expect("dir");
    fs::write(theirs.join("project.json"), "theirs").expect("file");
    let show = c.use_nas();
    assert!(show.at.ends_with("Show (2)"), "{}", show.at);
    assert_eq!(
        files(&theirs),
        [("project.json".to_owned(), b"theirs".to_vec())]
    );
    assert_eq!(files(&c.at("Show")), files(&c.at("nas/Show (2)")));
    // The same one is found again after a restart, and nothing is copied twice.
    c.worker = Worker::default();
    assert!(c.round().at.ends_with("Show (2)"));
    assert_eq!(
        fs::read_dir(c.at("nas")).expect("dir").count(),
        3,
        "two folders and the mark"
    );
}

#[test]
fn a_folder_that_would_copy_itself_is_refused_and_the_old_one_stays() {
    let mut c = cart("self");
    c.use_nas();
    for dir in ["Show", "Show/copy", "backup", ""] {
        let dir = c.at(dir).display().to_string();
        let show = c.order(Order::Use { dir });
        let said = show.said.expect("why");
        assert!(
            !said.ok && said.text.contains("must not be inside"),
            "{}",
            said.text
        );
        assert!(show.dir.ends_with("nas"));
    }
    assert!(!c.at("Show/copy").exists());
    let mut e = lock(&c.shared);
    assert!(e.order_third(Order::Use { dir: " ".into() }).is_err());
    e.copies.third.place = Place::default();
    assert!(e.order_third(Order::Eject).is_err());
}

#[test]
fn files_wait_while_a_take_rolls_and_the_take_that_rolls_is_not_touched() {
    let mut c = cart("rolls");
    c.take();
    c.use_nas();
    fs::write(c.at("Show/notes.txt"), "new").expect("file");
    lock(&c.shared).start_record().expect("roll");
    let show = c.order(Order::Again);
    assert_eq!((show.state, show.on_it, show.waiting), ("READY", 1, 0));
    assert!(!c.at("nas/Show/notes.txt").exists());
    lock(&c.shared).stop_record().expect("stop");
}
