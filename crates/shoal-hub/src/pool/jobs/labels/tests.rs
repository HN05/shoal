use super::Labels;

const ORIGIN: &str = "example.com/owner/repo";

fn labels(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn a_runner_takes_a_job_whose_labels_it_polled_for_in_its_repository() {
    let mut kept = Labels::default();
    let server = "server".to_owned().into();
    kept.keep(&server, ORIGIN, labels(&["linux", "shoal"]));
    assert!(kept.cover(&server, ORIGIN, &labels(&["shoal"])));
    assert!(!kept.cover(&server, ORIGIN, &labels(&["shoal", "macos"])));
    assert!(
        !kept.cover(&server, "example.com/owner/other", &labels(&["shoal"])),
        "a repository the machine never reported"
    );
    assert!(!kept.cover(&"mac".to_owned().into(), ORIGIN, &labels(&["shoal"])));
}

#[test]
fn a_later_report_replaces_the_labels() {
    let mut kept = Labels::default();
    let server = "server".to_owned().into();
    kept.keep(&server, ORIGIN, labels(&["shoal"]));
    kept.keep(&server, ORIGIN, labels(&["linux"]));
    assert!(!kept.cover(&server, ORIGIN, &labels(&["shoal"])));
}
