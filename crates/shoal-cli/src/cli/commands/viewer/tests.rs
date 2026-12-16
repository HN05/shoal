use super::*;

fn entry() -> QueueEntry {
    serde_json::from_value(serde_json::json!({
        "id": "q1",
        "kind": "launch",
        "repository_id": "repo",
        "name": "ui",
        "agent": "claude",
        "issue_title": null,
        "state": "starting",
        "position": null,
        "created_at": 0,
        "space_id": "ui",
    }))
    .unwrap()
}

fn followed(started: Option<QueueEntry>, again: Option<Origin>) -> Followed {
    let viewer = Viewer {
        started: started.map(Box::new),
        again,
        ..Viewer::default()
    };
    Followed::Session {
        space: "ui".into(),
        viewer,
    }
}

fn place() -> Origin {
    serde_json::from_value(serde_json::json!({"host": "tmux", "place": "%7"})).unwrap()
}

#[test]
fn an_attach_resumes_only_once_it_has_a_session_to_return_to() {
    assert_eq!(resume_point(&followed(None, None)), None);
    let place = place();
    let resumed = followed(None, Some(place.clone()));
    assert_eq!(resume_point(&resumed), Some(View::Session { place }));
}

#[test]
fn a_start_resumes_by_following_its_entry() {
    let following = followed(Some(entry()), None);
    let entry = Box::new(entry());
    assert_eq!(resume_point(&following), Some(View::Started { entry }));
}

#[test]
fn a_demo_resumes_as_its_demo() {
    let demo = Followed::Demo {
        space: "ui".into(),
        name: "tui".into(),
        terminal: Terminal::default(),
    };
    let name = "tui".to_owned();
    assert_eq!(resume_point(&demo), Some(View::Demo { name }));
}

#[test]
fn the_installed_release_reads_the_view_back_from_its_arguments() {
    for view in [View::Demo { name: "tui".into() }, View::Conversation] {
        reads_back(view);
    }
}

fn reads_back(view: View) {
    use clap::Parser as _;
    let again = ViewedAgain {
        space: "ui".into(),
        machine: "fedora".into(),
        view,
    };
    let arguments = resume_arguments(Path::new("/state"), &again);
    let cli = crate::cli::Cli::try_parse_from(std::iter::once("shoal".into()).chain(arguments));
    let cli = cli.unwrap();
    assert_eq!(cli.state_dir.as_deref(), Some(Path::new("/state")));
    let Some(crate::cli::Command::Sessions(crate::cli::args::sessions::SessionsCommand::Attach(
        args,
    ))) = cli.command
    else {
        panic!("not an attach: {:?}", cli.command);
    };
    assert_eq!(args.resume, Some(again));
}
