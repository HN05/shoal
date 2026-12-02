use shoal_protocol::change_log::{EntryQuery, Sequence};

use crate::{
    daemon::{
        scope::{Caller, Scoped},
        test_support::{chat, manager},
    },
    protocol::DaemonMethod,
};

fn change_log() -> DaemonMethod {
    DaemonMethod::ChangeLog(EntryQuery {
        after: Sequence::START,
        space: None,
        class: None,
        limit: 10,
    })
}

#[tokio::test]
async fn only_the_user_reads_the_change_log() {
    let (_temp, manager) = manager().await;
    let space = chat(&manager, "talk", "worker", None, None).await;
    let scoped = Caller::of_space(space.id.clone());

    let refused = change_log().scope(&manager, &scoped).await.unwrap_err();
    change_log().scope(&manager, Caller::root()).await.unwrap();

    assert!(
        refused.to_string().contains("only the user reads"),
        "{refused:#}"
    );
}

#[tokio::test]
async fn a_scoped_caller_reads_the_slow_record() {
    let (_temp, manager) = manager().await;
    let space = chat(&manager, "talk", "worker", None, None).await;
    let scoped = Caller::of_space(space.id.clone());
    let mut slow = DaemonMethod::SlowUnits {
        since: None,
        machine: None,
    };

    slow.scope(&manager, &scoped).await.unwrap();
}
