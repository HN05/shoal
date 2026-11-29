//! Ports the system gives out, each reserved under its name.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::{
    daemon::{Ports, Reserved},
    model::PortRequest,
};

impl Ports for Recorded {
    fn reserve_port<'a>(
        &'a self,
        _: &'a SpaceId,
        name: String,
        request: PortRequest,
        _: Option<&'a Caller>,
    ) -> BoxFuture<'a, Result<Reserved>> {
        let mut ports = self.0.ports.lock().unwrap();
        let port = *ports.entry(name).or_insert_with(|| {
            request.port.unwrap_or_else(|| {
                // One the system gave out, so tests running at once do not
                // reach each other's viewers.
                let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
                free.local_addr().unwrap().port()
            })
        });
        Box::pin(async move { Ok(Reserved::Port(port)) })
    }
}
