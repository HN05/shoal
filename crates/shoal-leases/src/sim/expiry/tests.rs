use super::*;
use anyhow::bail;

#[tokio::test]
async fn an_item_that_fails_keeps_none_after_it_and_every_failure_is_reported() {
    let mut attempted = Vec::new();
    let tried = try_each(vec![1, 2, 3, 4], |item| {
        attempted.push(item);
        async move {
            if item % 2 == 1 {
                bail!("device {item} cannot be deleted");
            }
            Ok(())
        }
    })
    .await;

    assert_eq!(attempted, [1, 2, 3, 4]);
    let error = format!("{:#}", tried.unwrap_err());
    assert_eq!(
        error,
        "device 1 cannot be deleted; device 3 cannot be deleted"
    );
}

#[tokio::test]
async fn items_that_all_succeed_report_nothing() {
    let tried = try_each(vec![1, 2], |_| async { Ok(()) }).await;
    assert!(tried.is_ok());
}
