//! What the devices subsystem needs of the rest of the daemon.
use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::device_ids::DeviceId;
use shoal_interface_derive::interface;
use shoal_store::Write;

/// What other subsystems keep of each device, such as its own app store
/// entries, which go with the device.
#[interface]
pub trait DeviceRecords: Send + Sync {
    /// Remove what is kept of every device but those of `kept`, which
    /// stay, in the transaction that removes the others.
    fn forget_other_devices(&self, tx: &Write<'_>, kept: &HashSet<DeviceId>) -> Result<()>;
}

/// The other machines of the network, which hold connections of devices.
#[interface]
pub trait Machines: Send + Sync {
    /// Tell the other machines that `devices` went, so that their
    /// connections there close.
    fn tell_revoked(&self, devices: Vec<DeviceId>);
}
