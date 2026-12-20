use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{agent::Agent, approvals::PushSpecification};

use super::record::ApprovedPushRecord;

pub(crate) fn samples() -> Vec<ApprovedPushRecord> {
    let forced = ApprovedPushRecord {
        push: PushSpecification {
            url: Some("https://forge.example/fork/repo.git".to_owned()),
            replaces: Some("1111111111111111111111111111111111111111".to_owned()),
            source: None,
            ..push()
        },
        worker: Some("push-1/2".to_owned()),
        cancelled: true,
        ..approved()
    };
    let deletion = ApprovedPushRecord {
        push: PushSpecification {
            commit: None,
            replaces: Some(String::new()),
            source: None,
            agent: Some(Agent::unchecked("claude".to_owned())),
            ..push()
        },
        ..approved()
    };
    vec![approved(), forced, deletion]
}

pub(crate) fn approved() -> ApprovedPushRecord {
    ApprovedPushRecord {
        workspace: SpaceId::from("work"),
        approval: "approval-1".to_owned(),
        push: push(),
        worker: None,
        cancelled: false,
    }
}

fn push() -> PushSpecification {
    PushSpecification {
        remote: "origin".to_owned(),
        url: None,
        destination: "refs/heads/topic".to_owned(),
        commit: Some("2222222222222222222222222222222222222222".into()),
        replaces: None,
        source: Some("topic".into()),
        agent: None,
    }
}
