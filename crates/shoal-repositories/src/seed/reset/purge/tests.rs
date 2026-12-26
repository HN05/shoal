use super::*;
use crate::{seed::state::SeedKey, stand_in::Fixture};
use shoal_core::test_support::repository;
use std::os::unix::fs::MetadataExt;

#[tokio::test]
async fn disk_cleanup_skips_busy_foreign_and_off_device_staging() -> anyhow::Result<()> {
    let fixture = Fixture::new().await;
    let checkout = repository(fixture.root.path(), "repo");
    let repo = fixture.register(checkout.display()).await;
    let layout = Layout::of(&repo, "target");
    layout.claim()?;
    let staged = Staging::of(&layout).prepare(&[])?;
    let device = staged.metadata()?.dev();
    let repositories = &fixture.repositories;
    let slot = repositories.seeds.slot(&SeedKey::new(&repo.id, "target"));
    let reset = slot.reset.lock().await;
    assert!(!repositories.purge_reset_on(&repo, device).await);
    drop(reset);
    let writer = slot.write_snapshot().await;
    assert!(!repositories.purge_reset_on(&repo, device).await);
    drop(writer);
    assert!(!repositories.purge_reset_on(&repo, !device).await);
    let mut foreign = repo.clone();
    foreign.id = "other".into();
    assert!(!repositories.purge_reset_on(&foreign, device).await);
    assert!(staged.exists(), "{}", staged.display());
    assert!(repositories.purge_reset_on(&repo, device).await);
    assert!(!staged.exists(), "{}", staged.display());
    assert!(!repositories.purge_reset_on(&repo, device).await);
    Ok(())
}
