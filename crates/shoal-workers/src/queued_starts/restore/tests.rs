use super::*;
use crate::sessions::HostName;

/// zmx names the session in the error, which tells the places apart.
fn session(name: &str) -> Origin {
    Origin::created(HostName::Zmx, name.to_owned())
}

async fn failure(rerun: Option<Origin>) -> String {
    let ran = Ran::create().unwrap();
    let open = async { Ok(session("shoal-test-opened")) };
    let restored = run_in_place(ran, async { Ok(rerun) }, open).await;
    format!("{:#}", restored.unwrap_err())
}

#[tokio::test(start_paused = true)]
async fn a_new_place_that_never_runs_the_restore_fails_it() {
    let error = failure(None).await;
    assert!(error.contains("never ran"), "{error}");
    assert!(error.contains("zmx session shoal-test-opened"), "{error}");
}

#[tokio::test(start_paused = true)]
async fn the_place_of_a_rerun_that_never_runs_the_restore_fails_it() {
    let error = failure(Some(session("shoal-test-stopped"))).await;
    assert!(error.contains("never ran"), "{error}");
    assert!(error.contains("zmx session shoal-test-stopped"), "{error}");
}

#[tokio::test(start_paused = true)]
async fn a_restore_that_runs_ends_the_wait() {
    let ran = Ran::create().unwrap();
    let file = ran.path().to_owned();
    let open = async move {
        std::fs::remove_file(file)?;
        Ok(session("shoal-test-opened"))
    };
    run_in_place(ran, async { Ok(None) }, open).await.unwrap();
}
