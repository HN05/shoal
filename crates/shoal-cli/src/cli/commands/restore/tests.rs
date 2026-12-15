use super::*;

fn removed(id: &str, launching: bool) -> RemovedSpace {
    let mut record = serde_json::json!({
        "workspace_id": id, "repository_id": null, "name": id,
        "links": {"issues": [], "prs": [], "opened": [], "related": []},
        "parent": shoal_protocol::model::SpaceRef::root(),
        "cause": "manual", "removed_at": 0, "expires_at": 0, "mode": "chat",
    });
    if launching {
        record["launch"] = serde_json::json!({"launch": {"agent": "codex", "prompt": "Fix it"}});
    }
    serde_json::from_value(record).unwrap()
}

#[test]
fn focus_resumes_the_launch_a_space_carried() {
    ensure_one_agent(&[removed("carried", true), removed("bare", false)]).unwrap();
    ensure_one_agent(&[removed("bare", false)]).unwrap_err();
}

#[test]
fn restore_accepts_a_parent_only_when_opening_spaces() {
    use clap::Parser;

    let parse =
        |args: &[&str]| crate::cli::Cli::try_parse_from([&["shoal", "restore"][..], args].concat());
    parse(&["e3148ec4-a6de-4c46-b6f4-2737dfcd0847", "--parent", "s3"]).unwrap();
    parse(&["--from", "-", "--parent", "0", "--no-resume"]).unwrap();
    for action in ["--checkpoint", "--discard-agent"] {
        let error = parse(&["s1", action, "--parent", "s3"]).unwrap_err();
        assert_eq!(
            error.kind(),
            clap::error::ErrorKind::ArgumentConflict,
            "{error}"
        );
    }
}

#[test]
fn a_worker_whose_worktree_stayed_lists_with_the_removed_workspaces() {
    let mut worker = removed("worker", false);
    worker.worked_in = Some("kept".into());
    let chat = removed("chat", false);
    let listed = [worker, chat];

    let (workspaces, chats) = targets::by_worktree(listed.iter().map(|space| (space, ())));

    let names = |group: Vec<(&RemovedSpace, ())>| -> Vec<String> {
        (group.into_iter())
            .map(|(space, ())| space.name.to_string())
            .collect()
    };
    assert_eq!(names(workspaces), ["worker"]);
    assert_eq!(names(chats), ["chat"]);
}
