use super::*;

#[tokio::test]
async fn the_daemon_reports_its_status_slow_units_and_change_log() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let status = user.result("shoal/daemon/status", json!({})).await;
    let slow = user.result("shoal/daemon/slow_units", json!({})).await;
    let first = json!({"limit": 1});
    let page = user.result("shoal/daemon/change_log", first).await;
    let after = json!({"after": page[0]["sequence"], "space": fixture.space(), "limit": 5});
    let next = user.result("shoal/daemon/change_log", after).await;
    let records = user.result("shoal/daemon/records", json!({})).await;

    conforms(&status, "shoal/daemon/status");
    assert_eq!(status["pid"], std::process::id(), "{status}");
    conforms(&slow, "shoal/daemon/slow_units");
    conforms(&page, "shoal/daemon/change_log");
    assert_eq!(page.as_array().map(Vec::len), Some(1), "{page}");
    conforms(&next, "shoal/daemon/change_log");
    let sequence = |entry: &Value| entry["sequence"].as_str().unwrap().parse::<i64>().unwrap();
    let sequences: Vec<i64> = next.as_array().unwrap().iter().map(sequence).collect();
    let first = sequence(&page[0]);
    assert!(sequences.iter().all(|sequence| *sequence > first), "{next}");
    conforms(&records, "shoal/daemon/records");
    assert!(!records.as_array().unwrap().is_empty(), "{records}");
}
