use super::*;
use crate::sessions::zmx::parse_list;

#[test]
fn only_a_session_marked_for_this_state_directory_awaits_its_rerun() {
    let sessions = parse_list(
        "  name=marked\tpid=7\tcreated=100\tshoal.rerun=abc\n\
         \x20 name=other\tpid=8\tcreated=100\tshoal.rerun=def\n\
         \x20 name=cleared\tpid=9\tcreated=100\tshoal.rerun=\n\
         \x20 name=bare\tpid=10\tcreated=100\n",
    );
    let awaits: Vec<&str> = (sessions.iter())
        .filter(|(_, fields)| awaits_rerun(fields, "abc"))
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(awaits, ["marked"]);
}
