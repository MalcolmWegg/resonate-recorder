//! Integration tests for filename templates, collision resolution, `_PARTn` naming,
//! alphanumeric Scene steppers, and Q24 Volume GUID drive binding.

use std::path::PathBuf;

use rr_storage::{
    part_continuation_path, render_take_path, resolve_bound_volume, scene_step_letter,
    scene_step_number, verify_volume_binding, DetectedVolume, TemplateContext, VolumeBinding,
    DEFAULT_PATH_TEMPLATE,
};

#[test]
fn templates_wild_track_part_and_collisions() {
    let root = std::env::temp_dir().join(format!("rr-storage-tpl-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let mut ctx = TemplateContext::film_default("MyFilm", "12A", 3);
    let p1 = render_take_path(&root, DEFAULT_PATH_TEMPLATE, &ctx);
    assert!(p1.ends_with("MyFilm/S001/12A_T03.WAV"));

    // Create p1 so next call resolves collision to _01 (never overwrites!)
    std::fs::create_dir_all(p1.parent().unwrap()).unwrap();
    std::fs::write(&p1, b"x").unwrap();
    let p2 = render_take_path(&root, DEFAULT_PATH_TEMPLATE, &ctx);
    assert!(p2.ends_with("MyFilm/S001/12A_T03_01.WAV"));

    // Wild track suffix
    ctx.wild_track = true;
    let pw = render_take_path(&root, DEFAULT_PATH_TEMPLATE, &ctx);
    assert!(pw.ends_with("MyFilm/S001/12A_WILD_T03.WAV"));

    // Auto-split _PART2 -> _PART3
    let part2 = part_continuation_path(&p1, 2);
    assert!(part2.ends_with("12A_T03_PART2.WAV"));
    let part3 = part_continuation_path(&part2, 3);
    assert!(part3.ends_with("12A_T03_PART3.WAV"));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn alphanumeric_scene_steppers_and_volume_guid_q24() {
    assert_eq!(scene_step_letter("12"), "12A");
    assert_eq!(scene_step_letter("12A"), "12B");
    assert_eq!(scene_step_letter("12Z"), "12AA");
    assert_eq!(scene_step_number("12B"), "13");
    assert_eq!(scene_step_number("A12B"), "A13");

    let binding = VolumeBinding {
        role: "Backup".into(),
        volume_guid: "\\\\?\\Volume{AAAA-1111}\\".into(),
        volume_label: "DIT_SSD_01".into(),
        mount_path: PathBuf::from("E:\\"),
        is_removable: true,
    };
    let swapped = DetectedVolume {
        volume_guid: "\\\\?\\Volume{AAAA-1111}\\".into(),
        volume_label: "DIT_SSD_01".into(),
        mount_path: PathBuf::from("F:\\"),
        filesystem: "exFAT".into(),
        is_removable: true,
    };
    let wrong = DetectedVolume {
        volume_guid: "\\\\?\\Volume{BBBB-2222}\\".into(),
        volume_label: "OTHER_USB".into(),
        mount_path: PathBuf::from("E:\\"),
        filesystem: "exFAT".into(),
        is_removable: true,
    };

    assert!(verify_volume_binding(&binding, &swapped).is_ok());
    assert!(verify_volume_binding(&binding, &wrong).is_err());
    let mounted = [wrong, swapped];
    let resolved = resolve_bound_volume(&binding, &mounted).unwrap();
    assert_eq!(resolved.mount_path, PathBuf::from("F:\\"));
}
