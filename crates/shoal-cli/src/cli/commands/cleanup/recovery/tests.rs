use super::*;

#[test]
fn disk_readings_distinguish_zero_free_bytes_from_a_failed_sample() {
    let mut disk = Disk {
        path: "/state".into(),
        device: Some(12),
        free_bytes: Some(0),
        pressure: Pressure::Stop,
    };
    let line = reading(&disk);
    for detail in ["/state", "device 12", "0 bytes free", "stop threshold"] {
        assert!(line.contains(detail), "{line}");
    }
    disk.free_bytes = None;
    disk.pressure = Pressure::Unknown;
    let line = reading(&disk);
    assert!(line.contains("free space unknown"), "{line}");
}
