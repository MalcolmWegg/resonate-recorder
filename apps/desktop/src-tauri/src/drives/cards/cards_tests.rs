use std::fs;
use std::path::Path;

use super::work::Worker;
use super::*;

const MB: u64 = 1024 * 1024;
type Shared = Arc<Mutex<DesktopEngine>>;

struct Cart {
    shared: Shared,
    base: PathBuf,
    worker: Worker,
}

impl Drop for Cart {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn cart(tag: &str) -> Cart {
    let base = std::env::temp_dir().join(format!("rr-cards-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let mut e = DesktopEngine::new();
    e.allow_offline_record = true;
    e.set_storage_paths(base.join("main").display().to_string(), None)
        .expect("folder");
    Cart {
        shared: Arc::new(Mutex::new(e)),
        base,
        worker: Worker::new(0),
    }
}

impl Cart {
    fn take(&self) -> String {
        let id = {
            let mut e = lock(&self.shared);
            e.start_record().expect("roll");
            let armed = |t: &&crate::cart::types::TrackDto| t.armed && !t.ltc_channel;
            let n = e.state.tracks.iter().filter(armed).count();
            e.recorder.try_push_frames(vec![0.25; 4_800 * n]);
            e.stop_record().expect("stop");
            e.state.takes[0].id.clone()
        };
        crate::takes::take_verify::spawn_take_verification(Arc::clone(&self.shared), id.clone());
        self.until(|e| e.state.takes[0].sha256.is_some());
        id
    }

    fn until(&self, done: impl Fn(&DesktopEngine) -> bool) {
        for _ in 0..3000 {
            if done(&lock(&self.shared)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it never came");
    }

    /// Only these cards are in, each with this much room.
    fn insert(&self, cards: &[(&str, u64)]) {
        let found = cards.iter().map(|(id, free)| {
            let at = self.at(id);
            fs::create_dir_all(&at).expect("card");
            Found {
                volume: Volume {
                    id: (*id).into(),
                    label: format!("LABEL {id}"),
                    file_system: "exfat".into(),
                    at,
                },
                free: *free,
                total: 64_000 * MB,
            }
        });
        lock(&self.shared).copies.cards.found = found.collect();
    }

    fn at(&self, id: &str) -> PathBuf {
        self.base.join(id)
    }

    fn order(&mut self, order: Order) -> SetDto {
        lock(&self.shared).order_card(1, order).expect("order");
        self.round()
    }

    fn round(&mut self) -> SetDto {
        self.worker.round(&self.shared);
        lock(&self.shared).copies.cards.sets[0].show.clone()
    }

    fn use_card(&mut self, id: &str) -> SetDto {
        self.order(Order::Use { id: id.into() })
    }

    fn banner(&self) -> Option<String> {
        let g = lock(&self.shared);
        let b = g.state.banners.iter().find(|b| b.code == "CARD_1")?;
        Some(b.message.clone())
    }

    /// Files on the card below its root, sorted.
    fn files(&self, id: &str) -> Vec<String> {
        fn walk(dir: &Path, root: &Path, all: &mut Vec<String>) {
            for f in fs::read_dir(dir).expect("dir").flatten() {
                if f.path().is_dir() {
                    walk(&f.path(), root, all);
                } else {
                    let p = f.path();
                    let p = p.strip_prefix(root).expect("below");
                    all.push(p.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        let mut all = Vec::new();
        walk(&self.at(id), &self.at(id), &mut all);
        all.sort();
        all
    }

    fn wavs(&self, id: &str) -> usize {
        let wav = |f: &&String| f.to_lowercase().ends_with(".wav");
        self.files(id).iter().filter(wav).count()
    }
}

const ROOM: u64 = 32_000 * MB;

#[test]
fn a_card_is_left_alone_until_it_is_chosen_and_then_known_again() {
    let mut c = cart("known");
    c.take();
    c.insert(&[("A", ROOM)]);
    let s = c.round();
    assert_eq!((s.state, s.waiting), ("NONE", 0));
    assert!(c.files("A").is_empty(), "nothing on a strange card");

    let s = c.use_card("A");
    assert_eq!((s.state, s.on_card, s.waiting), ("READY", 1, 0));
    assert!(s.speed.is_some() && s.problems.is_empty());
    assert_eq!(c.files("A").len(), 1, "no traces of the check or the copy");
    let main = lock(&c.shared).state.takes[0]
        .file_path
        .clone()
        .expect("file");
    let there = c.at("A").join(&c.files("A")[0]);
    assert_eq!(
        fs::read(&main).expect("main"),
        fs::read(there).expect("card")
    );

    c.insert(&[]);
    c.take();
    let s = c.round();
    assert_eq!((s.state, s.waiting), ("NONE", 1));
    assert!(c.banner().is_none(), "taken out in peace");
    // After a restart as well.
    c.worker = Worker::new(0);
    c.insert(&[("A", ROOM)]);
    let s = c.round();
    assert_eq!((s.state, s.on_card, s.waiting), ("READY", 2, 0));
}

#[test]
fn a_take_that_does_not_fit_goes_whole_onto_the_next_card() {
    let mut c = cart("full");
    c.take();
    c.insert(&[("A", ROOM)]);
    c.use_card("A");
    c.take();
    c.insert(&[("A", 100 * MB)]);
    let s = c.round();
    assert_eq!((s.state, s.on_card, s.waiting), ("FULL", 1, 1));
    let said = c.banner().expect("told");
    assert!(
        said.starts_with("CARD 1 IS FULL. 1 take is on no card"),
        "{said}"
    );
    assert!(c.files("A").iter().any(|f| f.ends_with(".mhl")), "closed");
    // Room that comes later does not open it again.
    c.insert(&[("A", ROOM)]);
    assert_eq!(c.round().state, "FULL");

    c.insert(&[("B", ROOM)]);
    let s = c.use_card("B");
    assert_eq!((s.state, s.on_card, s.waiting), ("READY", 1, 0));
    assert_eq!((c.wavs("A"), c.wavs("B")), (1, 1));
    assert!(c.banner().is_none());
    let s = c.order(Order::CopyAll);
    assert_eq!((s.on_card, c.wavs("B")), (2, 2));
}

#[test]
fn an_edited_take_is_brought_up_to_date_and_the_old_file_goes() {
    let mut c = cart("edit");
    let id = c.take();
    c.insert(&[("A", ROOM)]);
    c.use_card("A");
    let before = c.files("A");
    let edit = |c: &Cart, scene: &str| {
        let old = lock(&c.shared).state.takes[0].sha256.clone();
        lock(&c.shared).state.takes[0].scene = scene.into();
        // As an edit does it: the file has another name and another checksum.
        let mut g = lock(&c.shared);
        let t = &mut g.state.takes[0];
        let from = PathBuf::from(t.file_path.clone().expect("file"));
        let to = from.with_file_name(format!("{scene}.wav"));
        let mut bytes = fs::read(&from).expect("read");
        bytes.extend_from_slice(scene.as_bytes());
        fs::write(&to, &bytes).expect("write");
        fs::remove_file(&from).expect("remove");
        t.file_path = Some(to.display().to_string());
        t.sha256 = Some(rr_storage::hash_file_readback(&to).expect("sum").sha256_hex);
        assert_ne!(old, t.sha256);
    };
    edit(&c, "42A");
    let s = c.round();
    assert_eq!((s.on_card, s.outdated, s.problems.len()), (1, 0, 0));
    let after = c.files("A");
    assert!(after.len() == 1 && after != before && after[0].ends_with("42A.wav"));

    // While the card is out it is only counted, and another card does not get it.
    c.insert(&[]);
    edit(&c, "43");
    assert_eq!((c.round().outdated, id.is_empty()), (1, false));
    c.insert(&[("B", ROOM)]);
    let s = c.use_card("B");
    assert_eq!((s.on_card, s.outdated), (0, 1));
    c.insert(&[("A", ROOM)]);
    let s = c.round();
    assert_eq!((s.on_card, s.outdated), (1, 0));
    assert!(c.files("A")[0].ends_with("43.wav"));
}

#[test]
fn what_is_on_the_card_already_is_never_overwritten() {
    let mut c = cart("strange");
    c.take();
    let g = lock(&c.shared);
    let main = PathBuf::from(g.recorder_primary_dir());
    let file = PathBuf::from(g.state.takes[0].file_path.clone().expect("file"));
    drop(g);
    let there = c.at("A").join(file.strip_prefix(&main).expect("below"));
    fs::create_dir_all(there.parent().expect("dir")).expect("dir");
    fs::write(&there, b"another show").expect("write");
    c.insert(&[("A", ROOM)]);
    let s = c.use_card("A");
    assert_eq!((s.on_card, s.waiting, s.problems.len()), (0, 1, 1));
    assert!(s.problems[0].contains("left alone"));
    assert_eq!(fs::read(&there).expect("read"), b"another show");
}

#[test]
fn a_damaged_take_and_a_broken_card_are_told() {
    let mut c = cart("bad");
    c.take();
    let file = lock(&c.shared).state.takes[0]
        .file_path
        .clone()
        .expect("file");
    let good = fs::read(&file).expect("read");
    fs::write(&file, &good[..good.len() - 4]).expect("write");
    c.insert(&[("A", ROOM)]);
    let s = c.use_card("A");
    assert!(s.problems[0].contains("not what was recorded"), "{s:?}");
    assert_eq!((s.on_card, c.files("A").len()), (0, 0));
    fs::write(&file, &good).expect("write");
    assert_eq!(c.order(Order::Again).on_card, 1);

    // The card has lost its folder: nothing can be written on it.
    c.take();
    fs::remove_dir_all(c.at("A")).expect("gone");
    let s = c.round();
    assert_eq!((s.state, s.waiting), ("FAULT", 1));
    assert!(c.banner().expect("told").contains("TAKEN OUT WHILE"));
    lock(&c.shared).copies.cards.found.clear();
    assert_eq!(c.round().state, "FAULT", "until it is back");
    c.insert(&[("A", ROOM)]);
    let s = c.round();
    assert_eq!((s.state, s.waiting), ("READY", 0));
    assert!(c.banner().is_none());
}

#[test]
fn an_order_and_the_main_drive_come_before_the_copies() {
    let mut c = cart("order");
    c.take();
    c.insert(&[("A", ROOM)]);
    lock(&c.shared).copies.cards.hold = true;
    let s = c.use_card("A");
    assert_eq!((s.on_card, c.files("A").len()), (0, 0), "held");
    lock(&c.shared).copies.cards.hold = false;
    assert_eq!(c.round().on_card, 1, "the order was not lost");
    let s = c.order(Order::Forget);
    assert_eq!(
        (s.state, c.files("A").len()),
        ("NONE", 1),
        "nothing is deleted"
    );
    let no = |set, id: &str| lock(&c.shared).order_card(set, Order::Use { id: id.into() });
    assert!(no(1, "Z").is_err() && no(3, "A").is_err() && no(0, "A").is_err());
}

#[test]
fn one_card_is_not_in_both_sets() {
    let mut c = cart("both");
    c.insert(&[("A", ROOM)]);
    c.use_card("A");
    let mut g = lock(&c.shared);
    let again = g.order_card(2, Order::Use { id: "A".into() });
    assert_eq!(again.expect_err("no"), "this is CARD 1 already");
}

#[test]
fn a_copy_goes_on_while_a_take_rolls() {
    let mut c = cart("roll");
    c.take();
    c.insert(&[("A", ROOM)]);
    lock(&c.shared).start_record().expect("roll");
    let s = c.use_card("A");
    assert_eq!((s.state, s.on_card), ("READY", 1));
    assert!(!c.files("A").iter().any(|f| f.ends_with(".mhl")));
    lock(&c.shared).stop_record().expect("stop");
}

#[test]
fn a_file_too_long_for_the_card_does_not_close_it() {
    let job = |size| copy::Job {
        from: PathBuf::new(),
        want: book::Entry::default(),
        size,
    };
    let gb = 1024 * MB;
    assert_eq!(job(5 * gb).room(ROOM, ROOM, "exfat"), None);
    let fat = job(5 * gb).room(ROOM, ROOM, "FAT32");
    assert!(matches!(fat, Some(copy::Failed::Take(why)) if why.contains("exFAT")));
    assert_eq!(job(3 * gb).room(ROOM, ROOM, "vfat"), None);
    let big = job(40 * gb).room(ROOM, ROOM, "exfat");
    assert!(matches!(big, Some(copy::Failed::Take(why)) if why.contains("too big")));
    assert_eq!(
        job(5 * gb).room(gb, ROOM, "exfat"),
        Some(copy::Failed::Full)
    );
}

#[test]
fn a_card_is_formatted_only_with_its_name_typed_and_never_a_built_in_drive() {
    let mut c = cart("format");
    c.take();
    c.insert(&[("A", ROOM)]);
    c.use_card("A");
    let mut say = |typed: &str| {
        let (id, name) = ("A".into(), "NEW".into());
        let typed = typed.into();
        let s = c.order(Order::Format { id, name, typed });
        assert_eq!((s.on_card, c.wavs("A")), (1, 1), "nothing happened");
        s.said.expect("said").text
    };
    assert_eq!(say("yes"), "type FORMAT LABEL A to format this card");
    // The folder of this test is no card: its drive is another one.
    assert_eq!(say("FORMAT LABEL A"), "another card is in its place now");
    lock(&c.shared).start_record().expect("roll");
    let (id, name, typed) = ("A".into(), String::new(), "FORMAT LABEL A".into());
    let no = lock(&c.shared).order_card(1, Order::Format { id, name, typed });
    assert_eq!(no.expect_err("no"), "Stop the take first");
    assert_eq!(care::clean_name(" dit card / 01 é"), "DIT_CARD__0");
    assert_eq!(care::password(""), "FORMAT");
}

#[test]
fn the_real_drive_of_this_computer_cannot_be_formatted() {
    let here = std::env::temp_dir();
    let Some(volume) = crate::drives::roll_delivery::volume_of(&here) else {
        return;
    };
    let typed = care::password(&volume.label);
    let card = Found {
        volume,
        free: 1,
        total: 1,
    };
    let no = care::may_format(&card, &typed, &[]);
    assert!(no.expect_err("never").contains("built into the computer"));
}

#[test]
fn a_take_is_copied_while_it_rolls_and_is_the_same_in_the_end() {
    let mut c = cart("live");
    c.insert(&[("A", ROOM)]);
    c.use_card("A");
    assert!(c.order(Order::Live { on: true }).live);
    let more = |c: &Cart| {
        let mut e = lock(&c.shared);
        let armed = |t: &&crate::cart::types::TrackDto| t.armed && !t.ltc_channel;
        let n = e.state.tracks.iter().filter(armed).count();
        for i in 0..20 {
            let x = i as f32 / 40.0;
            e.recorder.try_push_frames(vec![x; 48_000 / 4 * n]);
        }
    };
    lock(&c.shared).start_record().expect("roll");
    let mut sizes = Vec::new();
    for _ in 0..3 {
        more(&c);
        std::thread::sleep(Duration::from_millis(1300));
        c.round();
        let there = c.files("A");
        assert_eq!(there.len(), 1, "{there:?}");
        assert!(there[0].starts_with(copy::INCOMING));
        sizes.push(c.at("A").join(&there[0]).metadata().expect("file").len());
    }
    assert!(
        sizes[0] > 100_000 && sizes[0] < sizes[1] && sizes[1] < sizes[2],
        "{sizes:?}"
    );
    more(&c);
    let id = {
        let mut e = lock(&c.shared);
        e.stop_record().expect("stop");
        e.state.takes[0].id.clone()
    };
    crate::takes::take_verify::spawn_take_verification(Arc::clone(&c.shared), id);
    c.until(|e| e.state.takes[0].sha256.is_some());
    let s = c.round();
    assert_eq!((s.on_card, s.waiting, s.problems.len()), (1, 0, 0));
    let (there, take) = (c.files("A"), lock(&c.shared).state.takes[0].clone());
    assert_eq!(there.len(), 1, "{there:?}");
    let sum = rr_storage::hash_file_readback(&c.at("A").join(&there[0])).expect("sum");
    assert_eq!(Some(sum.sha256_hex), take.sha256);
    c.round();
    assert!(!c.at("A").join(copy::INCOMING).exists());
}

#[test]
fn a_followed_file_ends_up_the_same_whatever_was_changed_at_its_ends() {
    let base = std::env::temp_dir().join(format!("rr-follow-{}", std::process::id()));
    let (main, card) = (base.join("main"), base.join("card"));
    fs::create_dir_all(&main).expect("dir");
    fs::create_dir_all(&card).expect("dir");
    let file = main.join("a.wav");
    let mut bytes: Vec<u8> = (0..5_000_000u32).map(|i| (i * 31 % 251) as u8).collect();
    fs::write(&file, &bytes[..3_000_000]).expect("write");
    let mut f = follow::Follower::begin(&file, &card).expect("begin");
    let on = &mut || true;
    assert!(f.catch_up(ROOM, on).expect("copy"));
    bytes[4..60].fill(9);
    let end = bytes.len() - 40;
    bytes[end..].fill(7);
    let new = main.join("b.wav");
    fs::remove_file(&file).expect("remove");
    fs::write(&new, &bytes).expect("write");
    assert!(f.finish(&new, ROOM, on).expect("finish"));
    let there = card.join(copy::INCOMING).join("b.wav");
    assert!(fs::read(&there).expect("read") == bytes);
    let mut f = follow::Follower::begin(&new, &card).expect("begin");
    assert!(!f.catch_up(100 * MB, on).expect("no room"));
    follow::clear(&card);
    assert!(!card.join(copy::INCOMING).exists());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn the_first_take_of_the_next_show_is_not_taken_for_the_one_on_the_card() {
    let mut c = cart("next-show");
    c.insert(&[("A", 1 << 40)]);
    c.use_card("A");
    c.take();
    c.round();
    assert_eq!(c.wavs("A"), 1);
    // The same number, another take.
    {
        let mut g = lock(&c.shared);
        let t = &mut g.state.takes[0];
        t.tc_start = "23:00:00:00".into();
    }
    let s = c.round();
    assert_eq!((s.outdated, s.on_card), (0, 2), "{s:?}");
    let g = lock(&c.shared);
    let book = super::book::Book::load(Path::new(&g.recorder_primary_dir()), 0);
    assert_eq!(book.cards[0].takes.len(), 2);
}

#[test]
fn a_card_that_goes_away_while_a_rolling_take_is_copied_is_told() {
    let mut c = cart("live-pulled");
    c.insert(&[("A", ROOM)]);
    c.use_card("A");
    c.order(Order::Live { on: true });
    lock(&c.shared).start_record().expect("roll");
    c.round();
    assert!(!c.files("A").is_empty(), "it is followed");
    c.insert(&[]);
    assert_eq!(c.round().state, "FAULT");
    assert_eq!(c.round().state, "FAULT", "until it is in again");
    let said = c.banner().expect("told");
    assert!(
        said.contains("WAS TAKEN OUT WHILE IT WAS WRITTEN ON"),
        "{said}"
    );
    c.insert(&[("A", ROOM)]);
    assert_eq!(c.round().state, "READY");
    assert!(c.banner().is_none());
    lock(&c.shared).stop_record().expect("stop");
}

#[test]
fn a_card_is_not_called_full_for_files_that_are_deleted_already() {
    let mut c = cart("old-room");
    c.take();
    // What the finder saw before they were deleted.
    c.insert(&[("A", 100 * MB)]);
    let s = c.use_card("A");
    assert_eq!((s.state, s.on_card, s.waiting), ("READY", 1, 0));
}

#[test]
fn a_round_ends_although_the_take_grows_faster_than_it_is_read() {
    use std::io::Write;
    let base = std::env::temp_dir().join(format!("rr-grows-{}", std::process::id()));
    fs::create_dir_all(base.join("card")).expect("dir");
    let file = base.join("a.wav");
    fs::write(&file, vec![1u8; 3 * MB as usize]).expect("write");
    let mut f = follow::Follower::begin(&file, &base.join("card")).expect("begin");
    let mut asked = 0;
    let more = &mut || {
        asked += 1;
        let mut to = fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .expect("open");
        to.write_all(&vec![2u8; 2 * MB as usize]).expect("grow");
        asked < 50
    };
    assert!(f.catch_up(ROOM, more).expect("copy"));
    assert!(asked < 10, "{asked}");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn a_card_that_comes_back_in_another_place_is_looked_at_again() {
    let mut c = cart("place");
    c.insert(&[("A", ROOM)]);
    fs::remove_dir(c.at("A")).expect("gone");
    assert_eq!(c.use_card("A").state, "FAULT");
    c.insert(&[("B", ROOM)]);
    lock(&c.shared).copies.cards.found[0].volume.id = "A".into();
    assert_eq!(c.round().state, "READY");
}
