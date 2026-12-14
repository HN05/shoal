use super::{CheckedBlocker, Progress, Readiness, launch_readiness};

fn waiting(target: &str) -> CheckedBlocker {
    CheckedBlocker {
        target: target.into(),
        progress: Progress::Waiting(target.into()),
    }
}

#[test]
fn one_free_assignment_releases_only_the_automatic_waits() {
    let groups = [vec!["x".into(), "z".into()], vec!["y".into()]];
    assert_eq!(
        launch_readiness(&groups, vec![waiting("x"), waiting("y")]),
        Readiness::Waiting(vec!["x".into(), "y".into()])
    );
    assert_eq!(
        launch_readiness(&groups, vec![waiting("y")]),
        Readiness::Ready
    );
    assert_eq!(
        launch_readiness(&groups, vec![waiting("y"), waiting("explicit")]),
        Readiness::Waiting(vec!["explicit".into()])
    );
    let done = CheckedBlocker {
        target: "y".into(),
        progress: Progress::Done("fix".into()),
    };
    assert_eq!(
        launch_readiness(&groups, vec![waiting("z"), done]),
        Readiness::Ready
    );
}
