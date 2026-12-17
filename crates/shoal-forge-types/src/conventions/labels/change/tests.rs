use super::*;

#[test]
fn colors_take_six_hex_digits_with_or_without_a_hash() {
    assert_eq!(LabelColor::parse("#D73A4A").unwrap().digits(), "d73a4a");
    assert_eq!(
        LabelColor::parse("d73a4a").unwrap().hash_prefixed(),
        "#d73a4a"
    );
    for invalid in ["", "#", "d73a4", "d73a4a0", "##d73a4a", "g73a4a", "red"] {
        let refused = LabelColor::parse(invalid);
        assert!(refused.is_err(), "{invalid} parsed as {refused:?}");
    }
    let read: Result<LabelColor, _> = serde_json::from_str(r##""#00AAbb""##);
    assert_eq!(
        serde_json::to_string(&read.unwrap()).unwrap(),
        r#""00aabb""#
    );
    assert!(serde_json::from_str::<LabelColor>(r#""blue""#).is_err());
}

#[test]
fn a_new_label_takes_the_default_values() {
    let new = NewLabel::named("area/quay");
    assert_eq!(new.color.digits(), "ededed");
    assert_eq!((new.description.as_str(), new.exclusive), ("", None));
    assert_eq!(NewLabel::named(" ").check(), Err(LabelRefusal::BlankName));
}

#[test]
fn an_edit_needs_a_change_and_a_name_that_is_not_blank() {
    assert_eq!(
        LabelEdit::default().check("bug"),
        Err(LabelRefusal::Unchanged { name: "bug".into() })
    );
    let cleared = LabelEdit {
        description: Some(String::new()),
        ..LabelEdit::default()
    };
    assert_eq!(cleared.check("bug"), Ok(()));
    let blank = LabelEdit {
        name: Some(String::new()),
        ..LabelEdit::default()
    };
    assert_eq!(blank.check("bug"), Err(LabelRefusal::BlankName));
}
