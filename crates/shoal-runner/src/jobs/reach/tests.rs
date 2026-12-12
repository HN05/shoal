use super::*;

#[test]
fn a_fork_s_job_mounts_its_copy_of_the_shared_cargo_home_at_the_shared_path() {
    let directories = || {
        vec![
            PathBuf::from("/work/ci"),
            PathBuf::from("/caches/preset.cargo-home"),
            PathBuf::from("/tmp/ci"),
        ]
    };
    let shared = job_mounts(directories(), None);
    assert!(shared.iter().all(|mount| mount.source == mount.target));
    let private = (
        PathBuf::from("/tmp/ci/preset.cargo-home"),
        PathBuf::from("/caches/preset.cargo-home"),
    );
    let forked = job_mounts(directories(), Some(&private));
    assert_eq!(
        forked[1],
        JobMount {
            source: "/tmp/ci/preset.cargo-home".into(),
            target: "/caches/preset.cargo-home".into(),
        }
    );
    assert_eq!(forked[0], JobMount::at_host_path("/work/ci".into()));
}
