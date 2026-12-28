use rr_storage::{scene_step_letter, scene_step_number};

#[test]
fn alphanumeric_scene_steppers() {
    assert_eq!(scene_step_letter("12"), "12A");
    assert_eq!(scene_step_letter("12A"), "12B");
    assert_eq!(scene_step_letter("12Z"), "12AA");
    assert_eq!(scene_step_number("12B"), "13");
    assert_eq!(scene_step_number("A12B"), "A13");
}
