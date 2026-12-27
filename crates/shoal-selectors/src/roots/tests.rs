use super::*;

fn path(text: &str) -> Path {
    let [path] = <[Path; 1]>::try_from(Path::parse_all(text).unwrap()).unwrap();
    path
}

#[test]
fn a_path_follows_its_root_to_another_number() {
    let space = Root::Space(SpaceNumber::new(9));
    let repository = Root::Repository(RepositoryNumber::new(9));
    let machine = Root::Machine(MemberNumber::new(9));
    for (before, root, after) in [
        ("s3", space, "s9"),
        ("s3/t2", space, "s9/t2"),
        ("s3/t2/post4", space, "s9/t2/post4"),
        ("s3/review1", space, "s9/review1"),
        ("s3/s:-done/pr", space, "s9/s:-done/pr"),
        ("s3/progress", space, "s9/progress"),
        ("r1/pr42", repository, "r9/pr42"),
        ("r1/pr42/post3", repository, "r9/pr42/post3"),
        ("r1/pr:failing", repository, "r9/pr:failing"),
        ("m1/s/name", machine, "m9/s/name"),
        ("a7", Root::Alert(9), "a9"),
    ] {
        let path = path(before);
        assert!(path.root().is_some(), "{before}");
        assert_eq!(path.rooted(root).unwrap().to_string(), after);
    }
}

#[test]
fn a_root_of_another_kind_fits_no_path() {
    let machine = Root::Machine(MemberNumber::new(1));
    for text in ["s3", "s3/t2", "s3/pr", "r1/pr4/post2", "a7"] {
        assert_eq!(path(text).rooted(machine), None, "{text}");
    }
}

#[test]
fn a_set_of_every_entity_has_no_root() {
    assert_eq!(path("m:offline").root(), None);
    assert_eq!(path("t2").root(), None);
}
