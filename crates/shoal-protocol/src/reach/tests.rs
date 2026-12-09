use super::*;

#[test]
fn each_question_is_the_one_its_key_governs() {
    for question in Question::ALL {
        assert_eq!(Question::of_key(question.key()), Some(question));
    }
    assert_eq!(Question::of_key(PermissionKey::Merge), None);
}
