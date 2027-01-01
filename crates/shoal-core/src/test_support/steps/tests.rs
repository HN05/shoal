use std::{io::Read as _, process::Stdio, time::Duration};

use tokio::io::{AsyncBufReadExt as _, BufReader};

use super::{Steps, below};
use crate::test_support::{isolated_test, stalls::guard};

#[test]
fn lists_children_and_their_children_without_the_lister() {
    let listing = "  10  1 10 S child-of-init\n  20  7 20 S git\n  21 20 20 D git-remote\n  \
                   22  7  7 R ps\n  30 10 30 S other\n";
    assert_eq!(
        below(7, 22, listing),
        ["20  7 20 S git", "21 20 20 D git-remote"]
    );
}

#[tokio::test]
async fn a_blocked_runtime_still_has_its_step_reported() {
    let root = tempfile::tempdir().unwrap();
    let mut command = isolated_test(
        root.path(),
        "test_support::steps::tests::blocked_runtime_child",
    );
    command.stdin(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let mut next = async || {
        guard("the child's report", lines.next_line())
            .await
            .unwrap()
            .unwrap()
    };

    assert_eq!(
        next().await,
        "still at step after 10ms: blocking the runtime"
    );
    let descendants = next().await;
    assert!(
        descendants.starts_with("descendants: [") && descendants.contains("cat"),
        "{descendants}"
    );

    drop(child.stdin.take());
    assert_eq!(next().await, "later reached step: unblocked");
    assert!(
        guard("the child's exit", child.wait())
            .await
            .unwrap()
            .success()
    );
}

/// Its current-thread runtime stays blocked until the parent closes its
/// standard input.
#[tokio::test]
#[ignore = "isolated helper launched by the blocked runtime test"]
async fn blocked_runtime_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let mut subprocess = std::process::Command::new("cat")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let steps = Steps::watch(Duration::from_millis(10), "blocking the runtime");
    std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
    steps.reach("unblocked");
    drop(subprocess.stdin.take());
    subprocess.wait().unwrap();
}
