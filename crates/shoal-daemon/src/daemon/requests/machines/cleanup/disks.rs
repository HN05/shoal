use super::Manager;
use crate::{config::overload::Overload, fsutil::disk_space::available_bytes};
use shoal_protocol::cleanup::machine::{Disk, Pressure};
use std::{collections::HashSet, os::unix::fs::MetadataExt, path::PathBuf};

pub(super) fn sample(manager: &Manager, paths: Vec<PathBuf>) -> Vec<Disk> {
    let config = manager.config();
    let mut seen = HashSet::new();
    std::iter::once(manager.paths.state.clone())
        .chain(paths)
        .filter_map(|path| {
            let device = path.metadata().ok().map(|meta| meta.dev());
            if device.is_some_and(|id| !seen.insert(id)) {
                return None;
            }
            let free_bytes = available_bytes(&path).ok();
            Some(Disk {
                path,
                device,
                free_bytes,
                pressure: pressure(&config.machine.overload, free_bytes),
            })
        })
        .collect()
}

pub(super) fn pressure(settings: &Overload, free: Option<u64>) -> Pressure {
    let disk = &settings.disk;
    let warning = &settings.warning;
    match free {
        None => Pressure::Unknown,
        Some(_) if !disk.enabled => Pressure::Disabled,
        Some(bytes) if bytes < disk.stop_free_bytes() => Pressure::Stop,
        Some(bytes) if bytes < disk.cleanup_free_bytes() => Pressure::Cleanup,
        Some(bytes) if warning.enabled && bytes < warning.disk_free_bytes() => Pressure::Warning,
        Some(bytes) if bytes < disk.reset_free_bytes() => Pressure::Reset,
        Some(_) => Pressure::Clear,
    }
}
