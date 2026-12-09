//! Free ports, each reserved under its name.
use std::collections::BTreeMap;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::test_support::ports::free_port;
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
        _: &'a Caller,
    ) -> BoxFuture<'a, Result<Reserved>> {
        let mut ports = self.0.ports.lock().unwrap();
        let port = match ports.get(&name) {
            Some(&port) => port,
            None => {
                let port = request.port.unwrap_or_else(|| unreserved_free_port(&ports));
                ports.insert(name, port);
                port
            }
        };
        Box::pin(async move { Ok(Reserved::Port(port)) })
    }
}

/// A loopback port free for a viewer to bind later that no name holds yet.
fn unreserved_free_port(reserved: &BTreeMap<String, u16>) -> u16 {
    free_port(|port| {
        !reserved.values().any(|&taken| taken == port)
            && std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
    })
}
