use futures_util::future::BoxFuture;
use shoal_daemon_base::{
    alerts::{NewAlert, Sent},
    notifications::{Coordinators, Source},
};

pub(crate) struct NoCoordinators;

impl Coordinators for NoCoordinators {
    fn tell<'a>(&'a self, _: NewAlert, _: bool, _: Source) -> BoxFuture<'a, anyhow::Result<Sent>> {
        panic!("Coordinators::tell is absent: the test supplies no Coordinators")
    }
}
