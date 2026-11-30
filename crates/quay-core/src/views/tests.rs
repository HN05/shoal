use super::stale_text;
use crate::{
    Msg,
    fixtures::{at, model_with},
    replica::{Source, Stale},
};

#[test]
fn a_stale_record_says_when_it_was_last_current() {
    let stale = |last_current| Stale { last_current };
    assert_eq!(
        stale_text(stale(Some(at(100))), at(400)),
        "Unreachable; last current 5m ago"
    );
    assert_eq!(
        stale_text(stale(None), at(400)),
        "Unreachable; never current"
    );
}

#[test]
fn a_notice_offers_its_dismissal() {
    let mut model = model_with(Vec::new());
    let reason = "gone".to_owned();
    model.update(Msg::SourceLost {
        source: Source::local(),
        reason,
    });
    let notices = model.screen().notices;
    assert_eq!(notices.len(), 1);
    model.update(notices[0].dismiss.msg.clone());
    assert!(model.screen().notices.is_empty());
}
