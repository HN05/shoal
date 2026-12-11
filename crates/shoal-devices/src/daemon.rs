use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::device_ids::DeviceId;
use shoal_interface_derive::interface;
use shoal_store::Write;

#[interface]
pub trait DeviceRecords: Send + Sync {
    fn forget_other_devices(&self, tx: &Write<'_>, kept: &HashSet<DeviceId>) -> Result<()>;
}

#[interface]
pub trait Machines: Send + Sync {
    fn tell_revoked(&self, devices: Vec<DeviceId>);
}
