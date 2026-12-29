use super::*;

struct Drives {
    base: PathBuf,
    roots: Vec<PathBuf>,
    shared: Arc<Mutex<DesktopEngine>>,
}

impl Drop for Drives {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

/// One take, `D001/1_T01.WAV` on two drives.
fn drives(tag: &str) -> Drives {
    let base = std::env::temp_dir().join(format!("rr-move-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let roots = vec![base.join("a"), base.join("b")];
    for r in &roots {
        fs::create_dir_all(r.join("D001")).expect("folder");
        fs::write(r.join("D001/1_T01.WAV"), "sound").expect("file");
    }
    let mut e = DesktopEngine::with_folders(roots[0].to_str(), roots[1].to_str());
    let mut t = crate::cart::seed::test_take();
    (t.roll, t.scene) = ("D001".into(), "1".into());
    (t.take, t.wild_track) = (1, false);
    t.filename = "1_T01.WAV".into();
    t.file_path = Some(roots[0].join("D001/1_T01.WAV").display().to_string());
    t.backup_path = Some(roots[1].join("D001/1_T01.WAV").display().to_string());
    t.mirror_verified = Some(true);
    e.state.takes = vec![t.clone()];
    persist_take_and_manifest(&t, &e.state, &roots[0]);
    let shared = Arc::new(Mutex::new(e));
    Drives {
        base,
        roots,
        shared,
    }
}

impl Drives {
    fn take(&self) -> TakeDto {
        self.shared.lock().expect("lock").state.takes[0].clone()
    }

    fn give_roll(&self, roll: &str) {
        let mut g = self.shared.lock().expect("lock");
        g.state.takes[0].roll = roll.into();
        g.state.takes[0].edit_owed = true;
        let t = g.state.takes[0].clone();
        persist_take_and_manifest(&t, &g.state, &self.roots[0]);
    }

    /// As in the take list.
    fn edit(&self, scene: &str, take: u32, wild: bool) {
        let mut g = self.shared.lock().expect("lock");
        let id = g.state.takes[0].id.clone();
        let req =
            serde_json::json!({ "takeId": id, "scene": scene, "take": take, "wildTrack": wild });
        let req = serde_json::from_value(req).expect("request");
        let t = crate::takes::take_ops_bridge::edit_take(&mut g.state, req).expect("edit");
        persist_take_and_manifest(&t, &g.state, &self.roots[0]);
    }

    fn run(&self) -> Result<bool, String> {
        to_its_place(&self.shared, &mut self.take(), &self.roots)
    }

    /// The app starts again and reads the log.
    fn restart(&mut self) {
        let e = DesktopEngine::with_folders(self.roots[0].to_str(), self.roots[1].to_str());
        self.shared = Arc::new(Mutex::new(e));
    }

    fn sound(&self, drive: usize, file: &str) -> Option<String> {
        fs::read_to_string(self.roots[drive].join(file)).ok()
    }

    /// Both copies are there, the list knows both, and the old place is empty.
    fn assert_at(&self, file: &str, old: &str) {
        let t = self.take();
        let paths = [t.file_path, t.backup_path];
        for (n, path) in paths.into_iter().enumerate() {
            let want = self.roots[n].join(file);
            assert_eq!(path.as_deref().map(Path::new), Some(want.as_path()));
            assert_eq!(self.sound(n, file).as_deref(), Some("sound"));
            assert_eq!(self.sound(n, old), None);
        }
        assert_eq!(t.moving, None);
    }
}

#[test]
fn both_copies_go_together_and_never_onto_another_take() {
    let mut d = drives("both");
    let words = sidecar_path(&d.roots[0].join("D001/1_T01.WAV"));
    fs::write(&words, "words").expect("words");
    // The backup drive has a take of this name in the new roll, the main one has not.
    fs::create_dir_all(d.roots[1].join("D002")).expect("folder");
    fs::write(d.roots[1].join("D002/1_T01.WAV"), "another").expect("file");
    d.give_roll("D002");
    assert_eq!(d.run(), Ok(true));
    d.assert_at("D002/1_T01_01.WAV", "D001/1_T01.WAV");
    assert!(sidecar_path(&d.roots[0].join("D002/1_T01_01.WAV")).is_file() && !words.exists());
    assert_eq!(d.sound(1, "D002/1_T01.WAV").as_deref(), Some("another"));
    assert_eq!(d.run(), Ok(false), "it is there");
    d.restart();
    d.assert_at("D002/1_T01_01.WAV", "D001/1_T01.WAV");
}

#[test]
fn without_the_backup_drive_nothing_moves() {
    let mut d = drives("gone");
    d.give_roll("D002");
    let away = d.base.join("away");
    fs::rename(&d.roots[1], &away).expect("unplug");
    assert!(d.run().is_err() && d.sound(0, "D001/1_T01.WAV").is_some());
    d.restart();
    assert!(d.take().edit_owed && d.take().backup_path.is_none());
    assert!(d.run().is_err() && d.sound(0, "D001/1_T01.WAV").is_some());
    // The drive is back and cannot be written: the main copy comes back.
    let _ = fs::remove_dir_all(&d.roots[1]);
    fs::rename(&away, &d.roots[1]).expect("plug");
    fs::write(d.roots[1].join("D002"), "a file in the way").expect("file");
    d.restart();
    assert!(d.run().is_err());
    d.assert_at("D001/1_T01.WAV", "D002/1_T01.WAV");
    // And then it can.
    fs::remove_file(d.roots[1].join("D002")).expect("remove");
    assert_eq!(d.run(), Ok(true));
    d.assert_at("D002/1_T01.WAV", "D001/1_T01.WAV");
}

/// The power fails after no file, one file or both files have moved, and the new folder has
/// another take of the same name, which the start must not take for this one.
#[test]
fn a_power_cut_in_the_middle_of_a_move_is_put_right() {
    for files in 0..=2 {
        let mut d = drives(&format!("cut{files}"));
        for r in &d.roots {
            fs::create_dir_all(r.join("D002")).expect("folder");
            fs::write(r.join("D002/1_T01.WAV"), "another").expect("file");
        }
        d.give_roll("D002");
        let take = d.take();
        let p = plan(&take, &d.roots).expect("plan").expect("a move");
        note(&d.shared, &take, |t| t.moving = Some(p.moving.clone()));
        let backup = p.backup.clone().expect("backup");
        for step in [&p.main, &backup].into_iter().take(files) {
            go(step).expect("rename");
        }
        d.restart();
        assert!(d.take().edit_owed);
        d.run().expect("finished");
        d.assert_at("D002/1_T01_01.WAV", "D001/1_T01.WAV");
        for n in 0..2 {
            assert_eq!(d.sound(n, "D002/1_T01.WAV").as_deref(), Some("another"));
        }
        d.restart();
        d.assert_at("D002/1_T01_01.WAV", "D001/1_T01.WAV");
    }
}

/// After the power cut the backup drive is not there, and the operator changes the roll again.
#[test]
fn half_a_move_waits_for_the_backup_drive() {
    let mut d = drives("half");
    d.give_roll("D002");
    let take = d.take();
    let p = plan(&take, &d.roots).expect("plan").expect("a move");
    note(&d.shared, &take, |t| t.moving = Some(p.moving.clone()));
    go(&p.main).expect("rename");
    let away = d.base.join("away");
    fs::rename(&d.roots[1], &away).expect("unplug");
    d.restart();
    d.give_roll("D003");
    assert!(d.run().is_err());
    let _ = fs::remove_dir_all(&d.roots[1]);
    fs::rename(&away, &d.roots[1]).expect("plug");
    d.restart();
    assert_eq!(d.run(), Ok(true));
    d.assert_at("D003/1_T01.WAV", "D002/1_T01.WAV");
    assert_eq!(d.sound(1, "D001/1_T01.WAV"), None);
}

/// Scene, take and wild track are in the name, a number behind it keeps two takes apart, and an
/// edit of anything else leaves the name alone.
#[test]
fn an_edited_take_gets_the_name_on_both_drives() {
    let mut d = drives("name");
    d.edit("1", 1, false);
    assert_eq!((d.take().new_name, d.run()), (None, Ok(false)));
    fs::write(d.roots[1].join("D001/15_T03.WAV"), "another").expect("file");
    let words = sidecar_path(&d.roots[0].join("D001/1_T01.WAV"));
    fs::write(&words, "words").expect("words");
    d.edit("15", 3, false);
    // The app is closed before the files were touched.
    d.restart();
    assert_eq!(d.run(), Ok(true));
    d.assert_at("D001/15_T03_01.WAV", "D001/1_T01.WAV");
    assert_eq!(d.sound(1, "D001/15_T03.WAV").as_deref(), Some("another"));
    assert!(sidecar_path(&d.roots[0].join("D001/15_T03_01.WAV")).is_file() && !words.exists());
    assert_eq!((d.take().new_name, d.run()), (None, Ok(false)));
    d.edit("16/2", 3, true);
    d.give_roll("D002");
    assert_eq!(d.run(), Ok(true));
    d.assert_at("D002/16_2_WILD_T03.WAV", "D001/15_T03_01.WAV");
    // Changed and changed back: nothing to do.
    d.edit("9", 3, true);
    d.edit("16/2", 3, true);
    assert_eq!(d.run(), Ok(false));
    d.edit("16/2a", 3, true);
    assert_eq!(d.run(), Ok(true));
    d.edit("16/2A", 3, true);
    assert_eq!(d.run(), Ok(true));
    d.assert_at("D002/16_2A_WILD_T03.WAV", "D002/16_2_WILD_T03.WAV");
    d.restart();
    d.assert_at("D002/16_2A_WILD_T03.WAV", "D002/16_2_WILD_T03.WAV");
}

/// What a rescue put behind the name stays. A file that was never called after its take keeps
/// its name.
#[test]
fn other_names_stay() {
    for (file, after) in [
        ("1_T01_RESCUE.WAV", "2_T01_RESCUE.WAV"),
        ("1_T01_02.WAV", "2_T01.WAV"),
        ("1_T011.WAV", "1_T011.WAV"),
        ("ZOOM0007.WAV", "ZOOM0007.WAV"),
    ] {
        let d = drives(&format!("other{}", file.len()));
        {
            let mut g = d.shared.lock().expect("lock");
            let t = &mut g.state.takes[0];
            t.filename = file.into();
            for (r, path) in d.roots.iter().zip([&mut t.file_path, &mut t.backup_path]) {
                let to = r.join("D001").join(file);
                fs::rename(r.join("D001/1_T01.WAV"), &to).expect("rename");
                *path = Some(to.display().to_string());
            }
        }
        d.edit("2", 1, false);
        assert_eq!(d.run(), Ok(file != after), "{file}");
        d.assert_at(&format!("D001/{after}"), "D001/1_T01.WAV");
    }
}

/// The power fails after no file, one file or both files have the new name.
#[test]
fn a_power_cut_in_the_middle_of_a_rename_is_put_right() {
    for (files, again) in [(0, false), (1, false), (2, false), (1, true), (2, true)] {
        let mut d = drives(&format!("ncut{files}{again}"));
        d.edit("2", 1, false);
        let take = d.take();
        let p = plan(&take, &d.roots).expect("plan").expect("a rename");
        note(&d.shared, &take, |t| t.moving = Some(p.moving.clone()));
        let backup = p.backup.clone().expect("backup");
        for step in [&p.main, &backup].into_iter().take(files) {
            go(step).expect("rename");
        }
        d.restart();
        if again {
            d.edit("3", 1, false);
        }
        d.run().expect("finished");
        let (now, old) = if again { ("3", "2") } else { ("2", "1") };
        d.assert_at(
            &format!("D001/{now}_T01.WAV"),
            &format!("D001/{old}_T01.WAV"),
        );
        d.assert_at(&format!("D001/{now}_T01.WAV"), "D001/1_T01.WAV");
        assert_eq!(d.take().new_name, None);
    }
}
