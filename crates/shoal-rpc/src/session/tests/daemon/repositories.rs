use super::*;

#[tokio::test]
async fn a_renamed_repository_lists_by_its_new_name() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let path = fixture.daemon.repository.path.display().to_string();

    let rename = json!({"name": "renamed", "repository": path});
    let renamed = user.result("shoal/repositories/rename", rename).await;
    let listed = user.result("shoal/repositories/list", json!({})).await;

    conforms(&renamed, "shoal/repositories/rename");
    assert_eq!(renamed["name"], "renamed", "{renamed}");
    conforms(&listed, "shoal/repositories/list");
    let names: Vec<&Value> = (listed["entries"].as_array().unwrap().iter())
        .map(|entry| &entry["name"])
        .collect();
    assert!(names.contains(&&json!("renamed")), "{listed}");
}
