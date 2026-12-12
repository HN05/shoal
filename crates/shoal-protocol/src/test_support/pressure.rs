use crate::pressure::{Measured, Percent, PressureReading};

/// The machine's memory in use past its stop level.
pub const IN_USE: PressureReading = PressureReading::InUse {
    of: Measured::Machine,
    value: Percent::for_test(96.5),
    threshold: 95,
};

/// Shoal's work stalling on memory past its stop level.
pub const FULL_STALL: PressureReading = PressureReading::FullStall {
    of: Measured::Work,
    value: Percent::for_test(12.0),
    threshold: 10,
};
