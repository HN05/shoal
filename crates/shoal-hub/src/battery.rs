//! Whether this machine has a battery, and how it is powered now. On Linux
//! only a `power_supply` entry that powers the system counts, not a device
//! such as a mouse.
use std::sync::OnceLock;

/// How a machine is powered now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Power {
    /// Whether it runs on its battery, not on external power.
    pub on_battery: bool,
    /// How full its battery is, in whole percent.
    pub percent: u8,
}

impl Power {
    /// The battery level below which an `intermittent` machine on battery
    /// is at risk of going dark.
    const LOW: u8 = 20;

    /// Whether the machine may soon run out: on battery below
    /// [`Self::LOW`].
    pub(crate) fn low(&self) -> bool {
        self.on_battery && self.percent < Self::LOW
    }
}

/// Whether this machine has a battery, read once.
pub(crate) fn present() -> bool {
    static PRESENT: OnceLock<bool> = OnceLock::new();
    *PRESENT.get_or_init(read)
}

/// How this machine is powered now, none without a battery.
pub(crate) fn power() -> Option<Power> {
    present().then(read_power).flatten()
}

#[cfg(target_os = "macos")]
fn read() -> bool {
    iokit::internal_battery()
}

#[cfg(target_os = "linux")]
fn read() -> bool {
    powers_system_from_battery(std::path::Path::new("/sys/class/power_supply"))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn read() -> bool {
    false
}

#[cfg(target_os = "macos")]
fn read_power() -> Option<Power> {
    iokit::power()
}

#[cfg(target_os = "linux")]
fn read_power() -> Option<Power> {
    system_battery_power(std::path::Path::new("/sys/class/power_supply"))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn read_power() -> Option<Power> {
    None
}

/// The batteries under `class`, a `power_supply` class directory, that
/// power the system: of type `Battery`, with no `scope` or one other than
/// `Device`.
#[cfg(any(target_os = "linux", test))]
fn system_batteries(class: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Ok(supplies) = std::fs::read_dir(class) else {
        return Vec::new();
    };
    (supplies.flatten())
        .map(|supply| supply.path())
        .filter(|supply| {
            attribute(supply, "type").as_deref() == Some("Battery")
                && attribute(supply, "scope").as_deref() != Some("Device")
        })
        .collect()
}

#[cfg(any(target_os = "linux", test))]
fn attribute(supply: &std::path::Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(supply.join(name)).ok()?;
    Some(text.trim().to_owned())
}

/// Whether a supply under `class` is a battery that powers the system.
#[cfg(any(target_os = "linux", test))]
fn powers_system_from_battery(class: &std::path::Path) -> bool {
    !system_batteries(class).is_empty()
}

/// How the system batteries under `class` power it: on battery while one
/// discharges, at their mean level; none without one that says its level.
#[cfg(any(target_os = "linux", test))]
fn system_battery_power(class: &std::path::Path) -> Option<Power> {
    let batteries = system_batteries(class);
    let levels: Vec<u32> = (batteries.iter())
        .filter_map(|battery| attribute(battery, "capacity")?.parse().ok())
        .collect();
    let mean = levels
        .iter()
        .sum::<u32>()
        .checked_div(levels.len() as u32)?;
    let on_battery = (batteries.iter())
        .any(|battery| attribute(battery, "status").as_deref() == Some("Discharging"));
    Some(Power {
        on_battery,
        percent: mean.min(100) as u8,
    })
}

/// IOKit's power-source query.
#[cfg(target_os = "macos")]
mod iokit {
    use std::ffi::CStr;

    use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType};
    use objc2_io_kit::{
        IOPSCopyPowerSourcesInfo, IOPSCopyPowerSourcesList, IOPSGetPowerSourceDescription,
        IOPSGetProvidingPowerSourceType, kIOPSBatteryPowerValue, kIOPSCurrentCapacityKey,
        kIOPSInternalBatteryType, kIOPSMaxCapacityKey, kIOPSTypeKey,
    };

    /// Whether a power source is an internal battery.
    pub(super) fn internal_battery() -> bool {
        with_internal_battery(|_, _| Some(())).is_some()
    }

    /// How the internal battery powers the machine: on battery while
    /// battery power provides it, at its current capacity of its maximum;
    /// none when the battery does not say.
    pub(super) fn power() -> Option<super::Power> {
        with_internal_battery(|blob, description| {
            let number = |key| {
                value(description, key)?
                    .downcast::<CFNumber>()
                    .ok()?
                    .as_i32()
            };
            let (current, max) = (
                number(kIOPSCurrentCapacityKey)?,
                number(kIOPSMaxCapacityKey)?,
            );
            let percent = (i64::from(current) * 100).checked_div(i64::from(max))?;
            // SAFETY: the blob is the power sources' snapshot.
            let providing = unsafe { IOPSGetProvidingPowerSourceType(Some(blob)) };
            let on_battery = providing.is_some_and(|kind| kind == string(kIOPSBatteryPowerValue));
            Some(super::Power {
                on_battery,
                percent: percent.clamp(0, 100) as u8,
            })
        })
    }

    /// What `read` makes of the power sources' snapshot and the description
    /// of the first internal battery among them, none without one or when
    /// `read` makes nothing of it.
    fn with_internal_battery<T>(read: impl Fn(&CFType, &CFDictionary) -> Option<T>) -> Option<T> {
        let blob = IOPSCopyPowerSourcesInfo()?;
        // SAFETY: the blob is the power sources' snapshot.
        let sources = unsafe { IOPSCopyPowerSourcesList(Some(&blob)) }?;
        // SAFETY: the list holds Core Foundation objects.
        let sources = unsafe { sources.cast_unchecked::<CFType>() };
        let battery = string(kIOPSInternalBatteryType);
        (0..sources.len()).find_map(|index| {
            let source = sources.get(index)?;
            // SAFETY: the source is one of the snapshot's.
            let description = unsafe { IOPSGetPowerSourceDescription(Some(&blob), Some(&source)) }?;
            let kind = value(&description, kIOPSTypeKey)?;
            (*kind == **battery)
                .then(|| read(&blob, &description))
                .flatten()
        })
    }

    /// `description`'s value for `key`, none when it has none.
    fn value(description: &CFDictionary, key: &CStr) -> Option<CFRetained<CFType>> {
        // SAFETY: a power source's description maps strings to Core
        // Foundation objects.
        let description = unsafe { description.cast_unchecked::<CFString, CFType>() };
        description.get(&string(key))
    }

    /// A Core Foundation string of IOKit's `key`.
    fn string(key: &CStr) -> CFRetained<CFString> {
        CFString::from_str(&key.to_string_lossy())
    }
}

#[cfg(test)]
mod tests;
