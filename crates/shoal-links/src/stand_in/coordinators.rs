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

    fn tell_machine(&self, _: NewAlert) -> BoxFuture<'_, anyhow::Result<Sent>> {
        panic!("Coordinators::tell_machine is absent: the test supplies no Coordinators")
    }
}
