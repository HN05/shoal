use std::{collections::BTreeMap, fs};

use shoal_core::{
    caches,
    config::repo::{Cache, CacheAccess},
    test_support::repository,
};
use shoal_ids::cache_claim_ids::CacheClaimId;
use shoal_protocol::cache_claims::{Claim, Directory};

use crate::stand_in::Fixture;

#[tokio::test]
async fn the_sweep_takes_the_directories_of_ended_claims() {
    let fixture = Fixture::new().await;
    let checkout = repository(fixture.root.path(), "repo");
    let repo = fixture.register(checkout.display()).await;
    let release = Cache {
        access: CacheAccess::None,
        ..Cache::default()
    };
    let configured = BTreeMap::from([("release".to_owned(), release)]);
    let [live, ended] = ["live", "ended"].map(|id| {
        let claim = Claim {
            id: CacheClaimId::from(id.to_owned()),
            caches: BTreeMap::from([("release".into(), Directory::Temporary)]),
        };
        let given = caches::claimed_directories(&repo, &configured, None, &claim).unwrap();
        let output = given["release"].join("output");
        fs::write(&output, "built\n").unwrap();
        output
    });
    let claims = &fixture.recorded.cache_claims;
    claims.lock().unwrap().insert("live".to_owned().into());

    let swept = fixture
        .repositories
        .sweep_temporary_caches(&*fixture.daemon);
    swept.await.unwrap();

    assert!(live.exists());
    assert!(!ended.exists());
}
