use super::*;
use shoal_protocol::state::BlockerKind;

#[test]
fn a_named_dependency_never_becomes_automatic() {
    let named = (BlockerKind::Issue, "i1".into());
    let other = (BlockerKind::Pr, "pr2".into());
    let first = vec![named.clone(), other.clone()];
    let second = vec![named];
    let explicit = HashSet::from(["i1"]);
    assert_eq!(
        automatic_groups([&first].into_iter(), explicit.clone()),
        [vec![&other]]
    );
    assert_eq!(
        automatic_groups([&first, &second].into_iter(), explicit),
        Vec::<Vec<&Target>>::new()
    );
}
