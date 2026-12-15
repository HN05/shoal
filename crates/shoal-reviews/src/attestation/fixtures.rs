use crate::reviews::{
    Author, Influence, InfluenceKind, Review, ReviewId, ReviewState, ReviewTarget, Severity,
};
use crate::stand_in::finding;
use crate::time::UnixTime;
use shoal_protocol::threads::{Outcome, Resolution, Sender, ThreadSpace};

/// Review `id` of `author`, in `state`, with `findings` findings, of which
/// the first `resolved` are resolved.
pub(crate) fn review(
    id: i64,
    author: Author,
    state: ReviewState,
    (findings, resolved): (u32, u32),
) -> Review {
    Review {
        id: ReviewId(id),
        number: 1,
        workspace_id: "work".into(),
        workspace: "fix-login".into(),
        workspace_number: None,
        target: ReviewTarget::Workspace,
        author,
        state,
        head: Some("a1b2c3d".into()),
        base: None,
        created_at: UnixTime::from_seconds(1),
        ended_at: None,
        summary: None,
        verdict: None,
        threads: (1..=findings)
            .map(|item| {
                let mut thread = finding(item, "src/a.rs", Severity::Blocker, "It panics.");
                thread.resolution = (item <= resolved).then(fixed);
                thread
            })
            .collect(),
        reopened: Vec::new(),
        posted: None,
        influences: Vec::new(),
        outdated: None,
        part: None,
    }
}

fn fixed() -> Resolution {
    Resolution {
        outcome: Outcome::Fixed,
        by: Sender::Space,
        by_space: Some("work".into()),
        resolved_at: UnixTime::from_seconds(2),
    }
}

pub(crate) fn reviewer() -> Author {
    Author::Reviewer {
        space: ThreadSpace::here("reviewer".into()),
        agent: "claude".into(),
    }
}

/// `review` as one whose reviewer the reviewed agent messaged.
pub(crate) fn influenced(mut review: Review) -> Review {
    review.influences.push(Influence {
        kind: InfluenceKind::Message,
        by: ThreadSpace::here("work".into()),
        at: UnixTime::from_seconds(1),
        vouched: false,
    });
    review
}
