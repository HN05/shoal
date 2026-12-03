use super::*;

fn checked<'a>(directory_id: Option<&'a str>, paths: &'a [PathBuf]) -> Event<'a> {
    Event::Checked {
        directory_id,
        workspace_paths: paths,
    }
}

#[test]
fn a_removal_starts_with_what_its_check_found() {
    let paths = [PathBuf::from("/work/fix")];
    assert_eq!(
        first(&checked(Some("1:2"), &paths)).unwrap(),
        RemovalRecord {
            directory_id: Some("1:2".to_owned()),
            workspace_paths: paths.to_vec(),
        }
    );
    assert!(first(&Event::SpacesRemoved).is_err());
}

#[test]
fn a_retry_before_its_spaces_are_gone_records_what_it_finds_again() {
    let paths = [PathBuf::from("/work/fix"), PathBuf::from("/work/docs")];
    assert_eq!(
        decide(RemovalState::RemovingSpaces, &checked(None, &paths)).unwrap(),
        Decision {
            next: None,
            record: Some(RemovalRecord {
                directory_id: None,
                workspace_paths: paths.to_vec(),
            }),
        }
    );
}

#[test]
fn removed_spaces_turn_the_removal_to_its_files_for_good() {
    assert_eq!(
        decide(RemovalState::RemovingSpaces, &Event::SpacesRemoved).unwrap(),
        Decision {
            next: Some(RemovalState::DeletingFiles),
            record: None,
        }
    );
    assert_eq!(
        decide(RemovalState::DeletingFiles, &Event::SpacesRemoved).unwrap(),
        Decision {
            next: None,
            record: None,
        }
    );
    let refused = decide(RemovalState::DeletingFiles, &checked(Some("1:2"), &[])).unwrap_err();
    assert!(refused.to_string().contains("being deleted"), "{refused:#}");
}
