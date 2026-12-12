//! A gateway that `shoal-sign-in-page` signs in through, for trying the
//! browser's side by hand.
use std::time::Duration;

use shoal_protocol::devices::Revocation;

use super::*;

/// The gateway's address, which the page names by default.
const ADDRESS: &str = "127.0.0.1:18431";

/// Serve a daemon, a provider that signs `HN05` in and a gateway at
/// [`ADDRESS`] until stopped. Run it with
/// `cargo nextest run -p shoal-gateway --run-ignored only --no-capture
/// serve_a_gateway_for_the_sign_in_page`, serve the page with `trunk serve`
/// in its crate, and open it. Creating the file the test prints revokes
/// every device, as `shoal network revoke --devices --all` does.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "serves until stopped, for a person at a browser"]
async fn serve_a_gateway_for_the_sign_in_page() {
    let provider = provider::StandIn::start("HN05").await;
    let issuer = provider.issuer.clone();
    let listener = TcpListener::bind(ADDRESS).await.unwrap();
    let fixture = Fixture::listening(provider, &issuer, listener).await;
    let trigger = tempfile::tempdir().unwrap();
    let revoke = trigger.path().join("revoke");
    shoal_core::outln!(
        "gateway at {}; touch {} to revoke every device",
        fixture.gateway,
        revoke.display()
    );
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if std::fs::remove_file(&revoke).is_ok() {
            let user = fixture.user();
            let revoked = shoal_client::devices::revoke(&user, Revocation::AllDevices).await;
            shoal_core::outln!("revoked: {:?}", revoked.unwrap());
        }
    }
}
