use super::*;
use serde_json::json;

#[test]
fn lists_need_numbers() {
    let forge = ForgeRepo::parse("https://gitlab.com/team/repo").unwrap();
    assert_eq!(
        listed_number(&forge, &json!({"iid": 3, "id": 9})).unwrap(),
        3
    );
    let forge = ForgeRepo::parse("https://forge.example/team/repo").unwrap();
    assert!(listed_number(&forge, &json!({"number": 0})).is_err());
    assert!(listed_number(&forge, &json!({"title": "Bug"})).is_err());
}
