use super::*;

#[test]
fn a_target_reads_back_as_its_record_keeps_it() {
    let pr = ReviewTarget::Pr {
        url: "https://forge.example/team/repo/pulls/8".parse().unwrap(),
        head: "topic".into(),
        base: "main".into(),
        publish: true,
    };
    for target in [pr, ReviewTarget::Workspace] {
        assert_eq!(read(&stored(&target)), target);
    }
}
