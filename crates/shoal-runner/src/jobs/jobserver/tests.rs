use super::*;

fn labels(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn a_job_that_reaches_shoal_runs_under_a_jobserver() {
    assert!(runs_under_jobserver(&labels(&["shoal"]), true, true));
    assert!(runs_under_jobserver(
        &labels(&["shoal", "docker"]),
        true,
        true
    ));
}

#[test]
fn a_plain_container_job_runs_under_no_jobserver() {
    assert!(!runs_under_jobserver(&labels(&["docker"]), true, true));
}

#[test]
fn a_job_runs_under_no_jobserver_without_memory_readings_or_an_estimate() {
    assert!(!runs_under_jobserver(&labels(&["shoal"]), false, true));
    assert!(!runs_under_jobserver(&labels(&["shoal"]), true, false));
}

#[test]
fn a_job_whose_tmp_dir_holds_whitespace_gets_no_fifo() {
    let fifo = fifo(Path::new("/work/.tmp/job")).unwrap();
    let (name, value) = variable(&fifo).unwrap();
    assert_eq!(name, "CARGO_MAKEFLAGS");
    assert!(
        value.ends_with("fifo:/work/.tmp/job/shoal-jobserver"),
        "{value}"
    );
    assert_eq!(
        super::fifo(Path::new("/Application Support/.tmp/job")),
        None
    );
}
