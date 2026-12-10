use rmpv::Value;

use super::failed_launch;

fn launch(mode: &str, repository: Option<&str>) -> Value {
    let mut fields = vec![(Value::from("mode"), Value::from(mode))];
    if let Some(repository) = repository {
        fields.push((Value::from("repository_id"), Value::from(repository)));
    }
    Value::Map(fields)
}

fn migrated(mut record: Value) -> Value {
    failed_launch(&mut record).unwrap();
    record
}

#[test]
fn a_failed_setup_works_in_its_repository_or_configures_without_one() {
    assert_eq!(
        migrated(launch("setup", Some("repo"))),
        launch("worker", Some("repo"))
    );
    assert_eq!(migrated(launch("setup", None)), launch("configure", None));
    assert_eq!(
        migrated(launch("plan", Some("repo"))),
        launch("plan", Some("repo"))
    );
}
