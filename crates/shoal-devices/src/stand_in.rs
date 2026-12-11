//! The service over a temporary store and a stand-in for the records other
//! subsystems keep of devices, which the tests of devices build.
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

use anyhow::Result;
use shoal_ids::device_ids::DeviceId;
use shoal_store::Write;

use crate::{
    Devices,
    daemon::{DeviceRecords, Machines},
};

/// The schemas beside core that the stores of the subsystem's tests keep.
pub(crate) const TESTED: shoal_store::Schemas = &[&crate::SCHEMA, &shoal_daemon_base::SCHEMA];

/// The devices other subsystems last kept records of, as the service told
/// them.
#[derive(Default)]
pub(crate) struct Forgotten(Mutex<Option<HashSet<DeviceId>>>);

impl Forgotten {
    /// Whether the service last had other subsystems forget `id`.
    pub(crate) fn forgot(&self, id: &DeviceId) -> bool {
        (self.0.lock().unwrap().as_ref()).is_some_and(|kept| !kept.contains(id))
    }
}

impl DeviceRecords for Forgotten {
    fn forget_other_devices(&self, _tx: &Write<'_>, kept: &HashSet<DeviceId>) -> Result<()> {
        *self.0.lock().unwrap() = Some(kept.clone());
        Ok(())
    }
}

/// A network of no other machine.
pub(crate) struct Alone;

impl Machines for Alone {
    fn tell_revoked(&self, _devices: Vec<DeviceId>) {}
}

/// The service over a temporary store.
pub(crate) struct Fixture {
    _root: tempfile::TempDir,
    pub(crate) devices: Devices,
    pub(crate) forgotten: Arc<Forgotten>,
}

impl Fixture {
    pub(crate) async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("state.db");
        let store = shoal_store::test_support::unsynced_store_with(path, TESTED)
            .await
            .unwrap();
        let forgotten = Arc::new(Forgotten::default());
        Self {
            _root: root,
            devices: Devices::new(store, forgotten.clone()),
            forgotten,
        }
    }
}
