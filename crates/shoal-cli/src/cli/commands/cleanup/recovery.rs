use shoal_protocol::cleanup::machine::{Disk, Pressure, Recovery};

pub(super) fn details(recovery: &Recovery) {
    let plan = &recovery.plan;
    match &plan.machine {
        Some(machine) => outln!("Machine {} ({})", machine.name, machine.id),
        None => outln!("This machine"),
    }
    for disk in &recovery.disks {
        outln!("{}", reading(disk));
    }
    for (id, targets) in &plan.outputs {
        for target in targets {
            outln!(
                "  {id}  {}  {} on device {}  {}",
                target.cache,
                target.path.display(),
                target.device,
                target.outputs.join(", ")
            );
        }
    }
    for (id, target) in &plan.caches {
        let estimate = recovery
            .cache_estimates
            .get(id)
            .map(|bytes| format!("estimated savings of {bytes} bytes"))
            .unwrap_or_else(|| "unknown savings".into());
        outln!(
            "  {id}  {} on device {}  {estimate}",
            target.path.display(),
            target.device
        );
    }
}

fn reading(disk: &Disk) -> String {
    let device = disk
        .device
        .map(|id| format!("device {id}"))
        .unwrap_or_else(|| "unknown device".into());
    let free = disk
        .free_bytes
        .map(|bytes| format!("{bytes} bytes free"))
        .unwrap_or_else(|| "free space unknown".into());
    let pressure = match disk.pressure {
        Pressure::Unknown => "pressure unknown",
        Pressure::Disabled => "protection disabled",
        Pressure::Stop => "below stop threshold",
        Pressure::Cleanup => "below cleanup threshold",
        Pressure::Warning => "below warning threshold",
        Pressure::Reset => "below output reset threshold",
        Pressure::Clear => "no disk pressure",
    };
    format!("{} ({device})  {free}  {pressure}", disk.path.display())
}

#[cfg(test)]
mod tests;
