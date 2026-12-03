use super::*;

fn checked<'a>(directory_id: Option<&'a str>, paths: &'a [PathBuf], unattended: bool) -> Event<'a> {
    Event::Checked {
        directory_id,
        workspace_paths: paths,
        unattended,
    }
}

fn removal(unattended: bool) -> RemovalRecord {
    RemovalRecord {
        directory_id: Some("1:2".to_owned()),
        workspace_paths: Vec::new(),
        unattended,
    }
}

#[test]
fn a_removal_starts_with_what_its_check_found() {
    let paths = [PathBuf::from("/work/fix")];
    assert_eq!(
        first(&checked(Some("1:2"), &paths, true)).unwrap(),
        RemovalRecord {
            directory_id: Some("1:2".to_owned()),
            workspace_paths: paths.to_vec(),
            unattended: true,
        }
    );
    assert!(first(&Event::SpacesRemoved).is_err());
    assert!(first(&Event::Withdrawn).is_err());
}

#[test]
fn a_retry_before_its_spaces_are_gone_records_what_it_finds_again() {
    let paths = [PathBuf::from("/work/fix"), PathBuf::from("/work/docs")];
    let decided = decide(
        RemovalState::RemovingSpaces,
        &removal(true),
        &checked(None, &paths, false),
    );
    assert_eq!(
        decided.unwrap(),
        Decision {
            next: Next::Stay,
            record: Some(RemovalRecord {
                directory_id: None,
                workspace_paths: paths.to_vec(),
                unattended: false,
            }),
        }
    );
}

#[test]
fn removed_spaces_turn_the_removal_to_its_files_for_good() {
    let record = removal(false);
    assert_eq!(
        decide(RemovalState::RemovingSpaces, &record, &Event::SpacesRemoved).unwrap(),
        Decision::to(Next::Move(RemovalState::DeletingFiles))
    );
    assert_eq!(
        decide(RemovalState::DeletingFiles, &record, &Event::SpacesRemoved).unwrap(),
        Decision::to(Next::Stay)
    );
    let refused = decide(
        RemovalState::DeletingFiles,
        &record,
        &checked(Some("1:2"), &[], false),
    )
    .unwrap_err();
    assert!(refused.to_string().contains("being deleted"), "{refused:#}");
}

#[test]
fn only_an_unattended_removal_that_deletes_nothing_yet_is_withdrawn() {
    let cases = [
        (RemovalState::RemovingSpaces, true, Next::Forget),
        (RemovalState::RemovingSpaces, false, Next::Stay),
        (RemovalState::DeletingFiles, true, Next::Stay),
        (RemovalState::DeletingFiles, false, Next::Stay),
    ];
    for (state, unattended, next) in cases {
        let decided = decide(state, &removal(unattended), &Event::Withdrawn).unwrap();
        assert_eq!(
            decided,
            Decision::to(next),
            "{state} unattended={unattended}"
        );
    }
}
