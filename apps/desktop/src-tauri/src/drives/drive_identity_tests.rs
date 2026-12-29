use super::*;

fn card(id: &str, at: &str) -> Option<Volume> {
    Some(Volume {
        id: id.into(),
        label: format!("CARD {id}"),
        file_system: String::new(),
        at: at.into(),
    })
}

fn see(e: &mut DesktopEngine, volume: Option<Volume>) -> (bool, Option<String>) {
    let saved = e.drives_seen(&[("/m/sd/rec".into(), volume)]).is_some();
    let mut b = e.state.banners.iter();
    let b = b.find(|b| b.code == BANNER_DRIVE_SWAPPED);
    (saved, b.map(|b| b.message.clone()))
}

#[test]
fn another_card_in_the_same_place_is_told_until_the_first_is_back() {
    let mut e = DesktopEngine::new();
    assert_eq!(see(&mut e, card("A", "/m/sd")), (true, None), "remembered");
    assert_eq!(see(&mut e, card("A", "/m/sd")), (false, None));
    assert_eq!(see(&mut e, None), (false, None), "gone is another alarm");
    let (saved, said) = see(&mut e, card("B", "/m/sd"));
    let said = said.expect("told");
    assert!(!saved && said.starts_with("MAIN DRIVE IS ANOTHER ONE"));
    assert!(said.contains("\"CARD B\" (B) is there now, before it was \"CARD A\" (A)"));
    assert_eq!(see(&mut e, card("A", "/m/sd")), (false, None));
}

#[test]
fn a_take_on_the_other_card_makes_it_the_right_one() {
    let mut e = DesktopEngine::new();
    see(&mut e, card("A", "/m/sd"));
    e.state.transport = crate::cart::types::UiTransportState::Recording;
    assert!(see(&mut e, card("B", "/m/sd")).1.is_some());
    assert!(
        see(&mut e, card("B", "/m/sd")).1.is_some(),
        "while it rolls"
    );
    e.state.transport = crate::cart::types::UiTransportState::Idle;
    assert_eq!(see(&mut e, card("B", "/m/sd")), (true, None));
    assert!(see(&mut e, card("A", "/m/sd")).1.is_some());
}

#[test]
fn a_drive_with_a_new_letter_is_found() {
    let mut k = Known::default();
    let folder = PathBuf::from("/m/d/rec");
    k.compare(&[(folder.clone(), card("A", "/m/d"))], false);
    let gone = [folder.clone()];
    k.find_moved(&gone, &[card("A", "/m/e").expect("card")]);
    assert_eq!(k.where_now(&folder), " (that drive is now at /m/e)");
    k.find_moved(&gone, &[card("A", "/m/d").expect("card")]);
    assert_eq!(k.where_now(&folder), "", "only the folder is missing");
    k.find_moved(&gone, &[card("B", "/m/e").expect("card")]);
    assert_eq!(k.where_now(&folder), "");
}

/// `RR_CARDS=/mount/a=ID=LABEL=FS cargo test -- --ignored real_cards`
#[test]
#[ignore = "needs mounted cards"]
fn real_cards_are_told_apart() {
    let cards = std::env::var("RR_CARDS").expect("RR_CARDS");
    for card in cards.split(',') {
        let mut words = card.split('=');
        let mut next = || words.next().expect("four words").to_owned();
        let (at, id, label, file_system) = (PathBuf::from(next()), next(), next(), next());
        let want = Volume {
            id,
            label,
            file_system,
            at,
        };
        let inside = want.at.join("rec");
        std::fs::create_dir_all(&inside).expect("folder");
        assert_eq!(
            crate::drives::roll_delivery::volume_of(&inside).as_ref(),
            Some(&want)
        );
        assert!(mounted().contains(&want));
    }
}
