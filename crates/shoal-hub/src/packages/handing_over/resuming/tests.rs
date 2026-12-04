use super::*;

#[test]
fn the_user_hears_each_stopped_command_a_resume_does_not_rerun() {
    assert_eq!(stopped_commands(&[]), "");
    let commands = [
        vec!["cargo".to_owned(), "test".to_owned()],
        vec!["make".to_owned()],
    ];
    let told = stopped_commands(&commands);
    assert!(told.contains("`cargo test`, `make`"), "{told}");
}
