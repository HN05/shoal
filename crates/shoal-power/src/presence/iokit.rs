use std::ffi::{CStr, c_ulong};

use anyhow::{Context, Result, bail};
use objc2_core_foundation::{CFBoolean, CFNumber, CFRetained, CFString, CFType};
use objc2_io_kit::{
    IOObjectRelease, IOPMFindPowerManagement, IOPMGetAggressiveness,
    IORegistryEntryCreateCFProperty, IOServiceClose, IOServiceGetMatchingService,
    IOServiceMatching, io_connect_t, io_object_t, kIOReturnSuccess, kPMMinutesToSleep,
};

/// `kIOMainPortDefault`, the default main port, which IOKit spells as null.
/// The named constant needs macOS 12.
const MAIN_PORT: u32 = 0;

pub fn clamshell() -> Result<(Option<bool>, Option<bool>)> {
    let root = Service::matching(c"IOPMrootDomain")?;
    Ok((
        root.boolean("AppleClamshellState"),
        root.boolean("AppleClamshellCausesSleep"),
    ))
}

/// The HID system's `HIDIdleTime`, in nanoseconds.
pub fn hid_idle_time() -> Result<i64> {
    (Service::matching(c"IOHIDSystem")?.number("HIDIdleTime"))
        .context("IOHIDSystem has no HIDIdleTime")
}

pub fn sleep_timer_minutes() -> Result<u64> {
    let root = PowerManagement::find()?;
    let mut minutes: c_ulong = 0;
    // SAFETY: `minutes` is valid for writes.
    let status = unsafe {
        IOPMGetAggressiveness(root.0, c_ulong::from(kPMMinutesToSleep), &raw mut minutes)
    };
    if status != kIOReturnSuccess {
        bail!("IOKit could not read the system sleep timer: {status:#x}");
    }
    Ok(minutes)
}

struct PowerManagement(io_connect_t);

impl PowerManagement {
    fn find() -> Result<Self> {
        match IOPMFindPowerManagement(MAIN_PORT) {
            0 => bail!("IOKit has no root power domain"),
            connection => Ok(Self(connection)),
        }
    }
}

impl Drop for PowerManagement {
    fn drop(&mut self) {
        IOServiceClose(self.0);
    }
}

struct Service(io_object_t);

impl Service {
    fn matching(class: &CStr) -> Result<Self> {
        let name = class.to_string_lossy();
        // SAFETY: `class` is NUL-terminated.
        let matching = unsafe { IOServiceMatching(class.as_ptr()) }
            .with_context(|| format!("IOKit could not match {name}"))?;
        // SAFETY: the main port is the default, and the call consumes the
        // matching dictionary.
        let entry = unsafe { IOServiceGetMatchingService(MAIN_PORT, Some((&*matching).into())) };
        if entry == 0 {
            bail!("IOKit has no {name}");
        }
        Ok(Self(entry))
    }

    fn boolean(&self, key: &str) -> Option<bool> {
        let property = self.property(key)?;
        property.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool)
    }

    fn number(&self, key: &str) -> Option<i64> {
        self.property(key)?.downcast_ref::<CFNumber>()?.as_i64()
    }

    fn property(&self, key: &str) -> Option<CFRetained<CFType>> {
        let key = CFString::from_str(key);
        // SAFETY: the entry is held, and no allocator means the default.
        unsafe { IORegistryEntryCreateCFProperty(self.0, Some(&key), None, 0) }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        IOObjectRelease(self.0);
    }
}
