//! Another recording folder brings its show with it, but not another format or other mics.

use super::*;

#[test]
fn a_folder_with_a_show_does_not_change_the_format_of_the_cart() {
    let dir = std::env::temp_dir().join(format!("rr-show-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let folder = dir.display().to_string();
    let mut old = DesktopEngine::with_folders(Some(&folder), None);
    old.state.tracks[0].name = "OTHER BOOM".into();
    old.set_audio_format(96_000, 16, "29.97 DF")
        .expect("format");
    old.set_slate(Some("77".into()), Some(9), None, None, None)
        .expect("slate");
    drop(old);

    let mut e = DesktopEngine::new();
    e.set_audio_format(48_000, 24, "25").expect("format");
    e.state.tracks[0].name = "BOOM".into();
    e.set_storage_paths(folder, None).expect("folder");
    assert_eq!((e.state.scene.as_str(), e.state.take), ("77", 9));
    assert_eq!((e.state.sample_rate, e.state.bit_depth), (48_000, 24));
    assert_eq!(e.state.fps, "25", "timecode must not change its rate");
    assert_eq!(e.state.tracks[0].name, "BOOM");
    let _ = std::fs::remove_dir_all(&dir);
}
