//! A native app reaches Shoal through the gateway with `shoal-client`'s
//! sign-in helper and gateway transport.
use shoal_core::test_support::stalls::{HANG_LIMIT, guard_within};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use anyhow::Result;
use shoal_client::{
    connection::Connector,
    gateway::{Browser, Device, Keeper, Kept, SignIn, Web, sign_in},
    platform::Boxed,
};
use shoal_ids::device_ids::DeviceId;
use shoal_protocol::{
    apps::store::AppScope,
    devices::Revocation,
    transfer::{PackageImport, PackageSource},
};

use super::*;

const APP: &str = "com.example.quay";
const APP_REDIRECT: &str = "com.example.quay:/signed-in";

/// The system's web authentication session, as the fixture's browser: it
/// follows the sign-in and allows a new client, counting the times it asks.
struct Session<'a> {
    fixture: &'a Fixture,
    approvals: AtomicUsize,
}

impl Browser for Session<'_> {
    fn authorize(&self, url: String) -> Boxed<'_, Result<String>> {
        Box::pin(async move {
            let Step::Redirected(to_provider) = self.fixture.get(&url).await else {
                anyhow::bail!("the gateway sent the browser nowhere");
            };
            let Step::Redirected(back) = self.fixture.get(&to_provider).await else {
                anyhow::bail!("the provider sent the browser nowhere");
            };
            match self.fixture.get(&back).await {
                Step::Redirected(returned) => Ok(returned),
                Step::Page(approval) => {
                    self.approvals.fetch_add(1, Ordering::Relaxed);
                    Ok(self.fixture.decide(&approval, "allow").await)
                }
            }
        })
    }
}

/// The app's Keychain, which instances of the app share, and the lock
/// that holds their renewals apart.
#[derive(Default)]
struct Keychain {
    kept: Mutex<Option<Kept>>,
    renewing: tokio::sync::Mutex<()>,
    /// Fail the next keep, as a full or locked Keychain does.
    failing: AtomicBool,
}

impl Keychain {
    fn kept(&self) -> Option<Kept> {
        self.kept.lock().unwrap().clone()
    }
}

impl Keeper for Keychain {
    fn load(&self) -> Boxed<'_, Result<Option<Kept>>> {
        Box::pin(async { Ok(self.kept()) })
    }

    fn keep<'a>(&'a self, kept: &'a Kept) -> Boxed<'a, Result<()>> {
        Box::pin(async {
            if self.failing.swap(false, Ordering::Relaxed) {
                anyhow::bail!("the Keychain is locked");
            }
            *self.kept.lock().unwrap() = Some(kept.clone());
            Ok(())
        })
    }

    fn forget<'a>(&'a self, device: &'a DeviceId) -> Boxed<'a, Result<()>> {
        Box::pin(async {
            let mut kept = self.kept.lock().unwrap();
            if kept.as_ref().is_some_and(|kept| kept.device == *device) {
                *kept = None;
            }
            Ok(())
        })
    }

    fn exclusively<'a>(&'a self, work: Boxed<'a, ()>) -> Boxed<'a, ()> {
        Box::pin(async move {
            let _renewing = self.renewing.lock().await;
            work.await;
        })
    }
}

impl Fixture {
    fn web(&self) -> Web {
        Web::new(self.http.clone())
    }

    fn app_sign_in(&self) -> SignIn {
        SignIn {
            gateway: self.gateway.parse().unwrap(),
            client: APP.parse().unwrap(),
            redirect: APP_REDIRECT.into(),
            name: "Quay on iPad".parse().unwrap(),
        }
    }

    /// The user, as `shoal network revoke` acts.
    pub(super) fn user(&self) -> Connector {
        Connector {
            paths: self.daemon.manager.paths.clone(),
            scope: None,
        }
    }
}

async fn own_entries(device: &Device) -> Result<usize> {
    let listed = shoal_client::apps::list(
        device,
        "quay".parse().unwrap(),
        AppScope::Device,
        Default::default(),
    );
    Ok(listed.await?.len())
}

#[tokio::test]
async fn a_streamed_import_gets_the_daemons_answer_after_the_upload_ends() {
    let fixture = Fixture::start("HN05").await;
    let browser = Session {
        fixture: &fixture,
        approvals: AtomicUsize::new(0),
    };
    let device = sign_in(
        fixture.web(),
        &browser,
        Arc::new(Keychain::default()),
        fixture.app_sign_in(),
    )
    .await
    .unwrap();
    let import = PackageImport {
        package: PackageSource::Stream,
        parent: None,
        repository: None,
        sessions: None,
        claim: Default::default(),
    };
    // Without a newline the daemon needs EOF to read the header.
    let mut package = &b"shoal workspace 0.0.1"[..];
    let answer = shoal_client::transfer::import_streamed(&device, import, &mut package);
    let error = guard_within(2 * HANG_LIMIT, "the daemon's answer to the upload", answer)
        .await
        .unwrap_err();

    assert!(format!("{error:#}").contains("Shoal 0.0.1"), "{error:#}");
}

#[tokio::test]
async fn a_native_app_signs_in_calls_shoal_renews_and_is_refused_once_revoked() {
    let fixture = Fixture::start("HN05").await;
    let browser = Session {
        fixture: &fixture,
        approvals: AtomicUsize::new(0),
    };
    let keychain = Arc::new(Keychain::default());

    let device = sign_in(
        fixture.web(),
        &browser,
        keychain.clone(),
        fixture.app_sign_in(),
    )
    .await
    .unwrap();
    assert_eq!(browser.approvals.load(Ordering::Relaxed), 1);
    assert_eq!(own_entries(&device).await.unwrap(), 0);

    let signed_in = keychain.kept().unwrap();
    device.renew().await.unwrap();
    let renewed = keychain.kept().unwrap();
    assert_eq!(renewed.device, signed_in.device);
    assert_ne!(renewed.renewal, signed_in.renewal);
    assert_eq!(own_entries(&device).await.unwrap(), 0);

    let revocation = Revocation::Device(renewed.device.clone());
    shoal_client::devices::revoke(&fixture.user(), revocation)
        .await
        .unwrap();

    let refused = own_entries(&device).await.unwrap_err();
    assert!(
        shoal_client::connection::signed_out(&refused),
        "{refused:#}"
    );
    let signed_out = device.signed_out().borrow().clone();
    assert!(
        signed_out.is_some(),
        "the app heard nothing of the revocation"
    );
    assert!(keychain.kept().is_none(), "the app kept a revoked device");
}

#[tokio::test]
async fn a_second_native_sign_in_from_an_approved_app_asks_nothing() {
    let fixture = Fixture::start("HN05").await;
    let browser = Session {
        fixture: &fixture,
        approvals: AtomicUsize::new(0),
    };
    let keychain = Arc::new(Keychain::default());
    let first = sign_in(
        fixture.web(),
        &browser,
        keychain.clone(),
        fixture.app_sign_in(),
    );
    first.await.unwrap();

    let second = sign_in(fixture.web(), &browser, keychain, fixture.app_sign_in());
    let device = second.await.unwrap();

    assert_eq!(browser.approvals.load(Ordering::Relaxed), 1);
    assert_eq!(own_entries(&device).await.unwrap(), 0);
    let devices = &fixture.daemon.manager.devices.list()[0].devices;
    assert_eq!(devices.len(), 2, "two sign-ins are two devices");
}

#[tokio::test]
async fn an_apps_own_sign_out_revokes_its_device() {
    let fixture = Fixture::start("HN05").await;
    let browser = Session {
        fixture: &fixture,
        approvals: AtomicUsize::new(0),
    };
    let keychain = Arc::new(Keychain::default());
    let device = sign_in(
        fixture.web(),
        &browser,
        keychain.clone(),
        fixture.app_sign_in(),
    )
    .await
    .unwrap();

    device.sign_out().await.unwrap();

    assert!(fixture.daemon.manager.devices.list()[0].devices.is_empty());
    assert!(keychain.kept().is_none());
    assert!(own_entries(&device).await.is_err());
}

#[tokio::test]
async fn two_instances_of_an_app_renewing_one_device_at_once_keep_it() {
    let fixture = Fixture::start("HN05").await;
    let browser = Session {
        fixture: &fixture,
        approvals: AtomicUsize::new(0),
    };
    let keychain = Arc::new(Keychain::default());
    let device = sign_in(
        fixture.web(),
        &browser,
        keychain.clone(),
        fixture.app_sign_in(),
    )
    .await
    .unwrap();
    let kept = keychain.kept().unwrap();
    let other = Device::new(fixture.web(), kept, keychain.clone());

    let (renewed, also_renewed) = tokio::join!(device.renew(), other.renew());

    renewed.unwrap();
    also_renewed.unwrap();
    assert_eq!(own_entries(&device).await.unwrap(), 0);
    assert_eq!(own_entries(&other).await.unwrap(), 0);
    assert!(other.signed_out().borrow().is_none());
}

#[tokio::test]
async fn a_device_whose_keeper_failed_renews_with_the_tokens_it_holds() {
    let fixture = Fixture::start("HN05").await;
    let browser = Session {
        fixture: &fixture,
        approvals: AtomicUsize::new(0),
    };
    let keychain = Arc::new(Keychain::default());
    let device = sign_in(
        fixture.web(),
        &browser,
        keychain.clone(),
        fixture.app_sign_in(),
    )
    .await
    .unwrap();

    keychain.failing.store(true, Ordering::Relaxed);
    assert!(
        device.renew().await.is_err(),
        "the failed keep went unreported"
    );
    device.renew().await.unwrap();

    assert_eq!(own_entries(&device).await.unwrap(), 0);
    assert!(device.signed_out().borrow().is_none());
}

#[tokio::test]
async fn signing_one_device_out_keeps_the_device_another_instance_signed_in() {
    let fixture = Fixture::start("HN05").await;
    let browser = Session {
        fixture: &fixture,
        approvals: AtomicUsize::new(0),
    };
    let keychain = Arc::new(Keychain::default());
    let first = sign_in(
        fixture.web(),
        &browser,
        keychain.clone(),
        fixture.app_sign_in(),
    );
    let first = first.await.unwrap();
    let second = sign_in(
        fixture.web(),
        &browser,
        keychain.clone(),
        fixture.app_sign_in(),
    );
    second.await.unwrap();
    let signed_in = keychain.kept().unwrap();

    first.sign_out().await.unwrap();

    assert_eq!(keychain.kept(), Some(signed_in));
}

#[tokio::test]
async fn renewing_one_device_keeps_the_device_another_instance_signed_in() {
    let fixture = Fixture::start("HN05").await;
    let browser = Session {
        fixture: &fixture,
        approvals: AtomicUsize::new(0),
    };
    let keychain = Arc::new(Keychain::default());
    let first = sign_in(
        fixture.web(),
        &browser,
        keychain.clone(),
        fixture.app_sign_in(),
    );
    let first = first.await.unwrap();
    let second = sign_in(
        fixture.web(),
        &browser,
        keychain.clone(),
        fixture.app_sign_in(),
    );
    second.await.unwrap();
    let signed_in = keychain.kept().unwrap();

    first.renew().await.unwrap();

    assert_eq!(keychain.kept(), Some(signed_in));
    assert_eq!(own_entries(&first).await.unwrap(), 0);
}

#[tokio::test]
async fn a_gateway_out_of_reach_fails_as_an_unreachable_daemon_does() {
    let fixture = Fixture::start("HN05").await;
    let browser = Session {
        fixture: &fixture,
        approvals: AtomicUsize::new(0),
    };
    let keychain = Arc::new(Keychain::default());
    sign_in(
        fixture.web(),
        &browser,
        keychain.clone(),
        fixture.app_sign_in(),
    )
    .await
    .unwrap();
    let reserved = tokio::net::TcpSocket::new_v4().unwrap();
    reserved.bind(([127, 0, 0, 1], 0).into()).unwrap();
    let gone = format!("http://{}", reserved.local_addr().unwrap());
    let kept = Kept {
        gateway: gone.parse().unwrap(),
        ..keychain.kept().unwrap()
    };
    let device = Device::new(fixture.web(), kept, keychain);

    let error = own_entries(&device).await.unwrap_err();

    assert!(
        shoal_client::connection::is_unreachable(&error),
        "{error:#}"
    );
    assert!(device.signed_out().borrow().is_none());
}

#[tokio::test]
async fn renewing_one_device_keeps_nothing_once_a_later_one_signed_out() {
    let fixture = Fixture::start("HN05").await;
    let browser = Session {
        fixture: &fixture,
        approvals: AtomicUsize::new(0),
    };
    let keychain = Arc::new(Keychain::default());
    let first = sign_in(
        fixture.web(),
        &browser,
        keychain.clone(),
        fixture.app_sign_in(),
    );
    let first = first.await.unwrap();
    let second = sign_in(
        fixture.web(),
        &browser,
        keychain.clone(),
        fixture.app_sign_in(),
    );
    second.await.unwrap().sign_out().await.unwrap();

    first.renew().await.unwrap();

    assert_eq!(keychain.kept(), None);
}
