use super::*;

fn removal(containers: &[&str], volumes: &[&str], networks: &[&str]) -> JobContainerRemoval {
    let owned = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
    JobContainerRemoval {
        containers: owned(containers),
        volumes: owned(volumes),
        networks: owned(networks),
    }
}

#[test]
fn a_merged_removal_deletes_what_either_names_once() {
    let listed = removal(&["c2"], &["job-env", "job"], &["job-network"]);
    let recorded = removal(&["c1"], &["job"], &["job-network"]);
    assert_eq!(
        listed.merged(recorded),
        removal(&["c1", "c2"], &["job", "job-env"], &["job-network"])
    );
}
