use super::*;

fn labels(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

const ELIGIBLE: Eligibility = Eligibility {
    memory_read: true,
    estimate_known: true,
    fifo_readable: true,
};

#[test]
fn a_job_that_reaches_shoal_runs_under_a_jobserver() {
    assert!(runs_under_jobserver(&labels(&["shoal"]), ELIGIBLE));
    assert!(runs_under_jobserver(
        &labels(&["shoal", "docker"]),
        ELIGIBLE
    ));
}

#[test]
fn a_plain_container_job_runs_under_no_jobserver() {
    assert!(!runs_under_jobserver(&labels(&["docker"]), ELIGIBLE));
}

#[test]
fn a_job_runs_under_no_jobserver_without_memory_readings_an_estimate_or_a_readable_fifo() {
    for eligibility in [
        Eligibility {
            memory_read: false,
            ..ELIGIBLE
        },
        Eligibility {
            estimate_known: false,
            ..ELIGIBLE
        },
        Eligibility {
            fifo_readable: false,
            ..ELIGIBLE
        },
    ] {
        let shoal = labels(&["shoal"]);
        assert!(
            !runs_under_jobserver(&shoal, eligibility),
            "{eligibility:?}"
        );
    }
}

#[test]
fn each_job_s_fifo_is_in_its_own_space_s_temporary_directory() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path(), &"repo".into());
    let first = fifo(&layout, &SpaceId::from("first")).unwrap().unwrap();
    let second = fifo(&layout, &SpaceId::from("second")).unwrap().unwrap();
    assert_ne!(first, second);
    let own = layout.locate(&SpaceId::from("first"));
    assert_eq!(first.parent(), Some(own.as_path()));
    assert!(own.is_dir(), "{own:?}");
    let (name, value) = variable(&first).unwrap();
    assert_eq!(name, "CARGO_MAKEFLAGS");
    assert!(
        value.ends_with(&format!("fifo:{}", first.display())),
        "{value}"
    );
}

#[test]
fn a_job_whose_temporary_directories_hold_whitespace_gets_no_fifo() {
    let layout = Layout::new(Path::new("/Application Support/shoal"), &"repo".into());
    assert!(!fifo_readable(&layout));
    assert_eq!(fifo(&layout, &SpaceId::from("job")).unwrap(), None);
}
