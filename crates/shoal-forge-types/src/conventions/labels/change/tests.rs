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

fn label(name: &str, color: &str, description: &str) -> Label {
    Label {
        name: name.into(),
        description: description.into(),
        color: color.into(),
        exclusive: false,
        source: LabelSource::Repository,
    }
}

#[test]
fn a_created_label_is_made_only_with_every_value_it_asked_for() {
    let new = NewLabel {
        color: LabelColor::parse("0e8a16").unwrap(),
        ..NewLabel::named("area/quay")
    };
    assert!(new.made(&label("area/quay", "#0E8A16", "")));
    assert!(!new.made(&label("area/quay", "#ededed", "")));
    let inherited = Label {
        source: LabelSource::Inherited,
        ..label("area/quay", "#0e8a16", "")
    };
    assert!(!new.made(&inherited));
}

#[test]
fn an_edit_is_made_once_the_label_has_each_value_it_sets() {
    let current = label("type/bug", "#d73a4a", "Something is broken");
    let edit = LabelEdit {
        name: Some("type/defect".into()),
        description: Some(String::new()),
        ..LabelEdit::default()
    };
    assert!(edit.made(&current, &label("type/defect", "#d73a4a", "")));
    assert!(!edit.made(&current, &current));
    assert!(!edit.made(&current, &label("type/defect", "#d73a4a", "Old")));
}
