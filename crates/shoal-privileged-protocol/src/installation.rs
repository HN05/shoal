//! What an installation of the service consists of. Root owns every path, and
//! only root may write to them.

pub const EXECUTABLE: &str = "/usr/local/libexec/shoal/shoal-privileged";
pub const POLICY: &str = "/etc/shoal/privileged.toml";
pub const SOCKET: &str = "/run/shoal/privileged.sock";
/// Its evidence of what it manages, which only root may read.
pub const STATE: &str = "/var/lib/shoal-privileged";

pub const SOCKET_UNIT: Unit = Unit {
    name: "shoal-privileged.socket",
    text: include_str!("../units/shoal-privileged.socket"),
};
pub const SERVICE_UNIT: Unit = Unit {
    name: "shoal-privileged.service",
    text: include_str!("../units/shoal-privileged.service"),
};

/// A systemd system unit, to install under its name and enable where it has
/// an `[Install]` section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unit {
    pub name: &'static str,
    pub text: &'static str,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting<'a>(unit: &'a Unit, key: &str) -> Option<&'a str> {
        let lines = unit.text.lines();
        lines
            .filter_map(|line| line.split_once('='))
            .find_map(|(name, value)| (name == key).then_some(value))
    }

    #[test]
    fn the_units_name_the_installed_paths() {
        assert_eq!(setting(&SOCKET_UNIT, "ListenStream"), Some(SOCKET));
        assert_eq!(setting(&SERVICE_UNIT, "ExecStart"), Some(EXECUTABLE));
        let state = setting(&SERVICE_UNIT, "StateDirectory").unwrap();
        assert_eq!(format!("/var/lib/{state}"), STATE);
    }

    #[test]
    fn the_service_holds_no_capability_without_an_operation_that_needs_it() {
        assert_eq!(setting(&SERVICE_UNIT, "CapabilityBoundingSet"), Some(""));
    }
}
