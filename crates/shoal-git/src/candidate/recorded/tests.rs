use super::*;

const TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const PARENT: &str = "86acc1ee52175ba5243d1eae16a28109a641fb3a";

fn commit(extra_headers: &str) -> String {
    format!(
        "tree {TREE}\nparent {PARENT}\nauthor Ada <ada@example.com> 981169506 +0100\n\
         committer Bo <bo@example.com> 981170000 -0500\n{extra_headers}\nSubject\n\nBody\n"
    )
}

#[test]
fn a_copy_on_the_same_tree_and_parent_is_the_commit_itself() {
    let object = commit("encoding ISO-8859-1\n");
    let recorded = parsed(object.as_bytes()).unwrap();
    assert_eq!(recorded.tree, TREE);
    assert_eq!(recorded.parent, Some(CommitId::from(PARENT)));
    assert_eq!(
        String::from_utf8(recorded.object(TREE, &PARENT.into())).unwrap(),
        object
    );
}

#[test]
fn a_copy_leaves_out_the_signature() {
    let signature = "gpgsig -----BEGIN PGP SIGNATURE-----\n \n abc\n -----END PGP SIGNATURE-----\n";
    let recorded = parsed(commit(signature).as_bytes()).unwrap();
    assert_eq!(
        String::from_utf8(recorded.object(TREE, &PARENT.into())).unwrap(),
        commit("")
    );
}

#[test]
fn a_new_message_drops_the_encoding() {
    let recorded = parsed(commit("encoding ISO-8859-1\n").as_bytes()).unwrap();
    let object = recorded.with_message(b"Squashed\n".to_vec());
    let object = String::from_utf8(object.object(TREE, &PARENT.into())).unwrap();
    assert!(!object.contains("encoding"), "{object}");
    assert!(object.ends_with("-0500\n\nSquashed\n"), "{object}");
}
