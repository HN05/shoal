use anyhow::Result;
use shoal_protocol::threads::{CloseCause, Outcome};

use super::*;

#[test]
fn each_outcome_comes_back_from_its_kind_and_details() -> Result<()> {
    let of = ItemNumber {
        space: 3.into(),
        item: 2,
    };
    for recorded in [
        Outcome::Answered,
        Outcome::Done,
        Outcome::Fixed,
        Outcome::FalsePositive {
            reason: "the caller checks".into(),
        },
        Outcome::WontFix {
            reason: "too costly".into(),
        },
        Outcome::Deferred {
            issue: "#12".into(),
        },
        Outcome::Duplicate { of },
        Outcome::Withdrawn { reason: None },
        Outcome::Withdrawn {
            reason: Some("merged".into()),
        },
        Outcome::Closed {
            cause: CloseCause::Removal,
        },
        Outcome::Dismissed {
            login: "ann".into(),
        },
    ] {
        let (kind, details) = split(&recorded);
        assert_eq!(outcome(kind, details)?, recorded);
    }
    Ok(())
}

#[test]
fn details_that_do_not_fit_the_kind_are_refused() {
    let reason = || Details {
        reason: Some("why".into()),
        ..Details::default()
    };
    let cause = Details {
        cause: Some(CloseCause::Completion),
        ..Details::default()
    };
    assert!(outcome(OutcomeKind::Answered, reason()).is_err());
    assert!(outcome(OutcomeKind::WontFix, Details::default()).is_err());
    assert!(outcome(OutcomeKind::Closed, Details::default()).is_err());
    assert!(outcome(OutcomeKind::Done, cause).is_err());
    assert!(outcome(OutcomeKind::Dismissed, reason()).is_err());
}
