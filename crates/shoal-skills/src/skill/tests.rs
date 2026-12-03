use super::*;

#[test]
fn a_file_path_stays_inside_the_folder() {
    for path in ["SKILL.md", "scripts/run.py"] {
        check_file_path(path).unwrap();
    }
    for path in ["", "../x", "/etc/passwd", "a/../../x", "./x", "a\\b"] {
        assert!(check_file_path(path).is_err(), "accepted {path:?}");
    }
}
