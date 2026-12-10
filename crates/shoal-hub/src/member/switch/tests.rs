use crate::member::{Link, stage::Notice};

fn notice(version: &str) -> Notice {
    Notice {
        version: version.into(),
        schema: 10,
    }
}

#[test]
fn a_switch_takes_only_the_notice_of_its_release() {
    let link = Link::default();
    link.noticed(notice("1.2.0"));

    assert_eq!(link.switches_from("1.3.0"), None);
    assert_eq!(link.stage_notice(), Some(notice("1.2.0")));
    assert_eq!(link.switches_from("1.2.0"), Some(notice("1.2.0")));
    assert_eq!(link.stage_notice(), None);
}
