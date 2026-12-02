use anyhow::Result;
use shoal_protocol::threads::{CloseCause, Outcome};

use super::*;

#[test]
fn each_outcome_comes_back_from_its_columns() -> Result<()> {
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
    ] {
        let (kind, details) = columns(&recorded);
        assert_eq!(outcome(kind, details.map(Json::into_inner))?, recorded);
    }
    Ok(())
}

#[test]
fn columns_that_do_not_fit_the_kind_are_refused() {
    let reason = || {
        Some(Details {
            reason: Some("why".into()),
            ..Details::default()
        })
    };
    let cause = Some(Details {
        cause: Some(CloseCause::Completion),
        ..Details::default()
    });
    assert!(outcome(OutcomeKind::Answered, reason()).is_err());
    assert!(outcome(OutcomeKind::WontFix, None).is_err());
    assert!(outcome(OutcomeKind::Closed, None).is_err());
    assert!(outcome(OutcomeKind::Done, cause).is_err());
}

/// Details as threads' rows keep them, which take every part of their shape.
pub(super) fn details() -> Vec<Details> {
    let details = serde_json::json!([
        {"reason": "the caller checks"},
        {"issue": "#12"},
        {"of": {"space_number": 3, "item": 2, "number": "3.2"}},
        {"cause": "completion"},
        {"cause": "removal"},
    ]);
    serde_json::from_value(details).unwrap()
}
