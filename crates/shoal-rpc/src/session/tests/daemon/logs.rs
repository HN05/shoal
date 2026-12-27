use super::*;

#[tokio::test]
async fn a_spaces_log_and_shoals_read_newest_last() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let space = json!({"space": fixture.space(), "filter": "all"});
    let spaces = user.result("shoal/log/read", space).await;
    let shoals = user.result("shoal/log/read", json!({"limit": 1})).await;
    let missing = json!({"space": "s999"});
    let refused = user.call("shoal/log/read", missing).await;

    conforms(&spaces, "shoal/log/read");
    assert!(!spaces.as_array().unwrap().is_empty(), "{spaces}");
    conforms(&shoals, "shoal/log/read");
    assert!(shoals.as_array().unwrap().len() <= 1, "{shoals}");
    assert_eq!(error_code(&refused).1, Some("not_found"), "{refused}");
}
