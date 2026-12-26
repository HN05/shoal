use anyhow::anyhow;
use shoal_ids::repository_ids::RepositoryId;

use super::Batches;
use crate::merge_queue::driver::Drive;

fn in_flight(repository: &RepositoryId) -> Batches {
    let batches = Batches::default();
    batches.lock().insert(repository.clone(), vec![1, 2]);
    batches
}

#[test]
fn a_queue_this_machine_stops_driving_shows_no_batch() {
    let repo = RepositoryId::from("repo");
    for drive in [
        Drive::Off,
        Drive::LeftToOthers,
        Drive::Stopped("the forge lacks checks".to_owned()),
    ] {
        let batches = in_flight(&repo);
        batches.settle(&repo, &Ok(drive));
        assert!(!batches.lock().contains_key(&repo));
    }
}

#[test]
fn a_queue_this_machine_drives_or_observes_keeps_its_batch() {
    let repo = RepositoryId::from("repo");
    for drive in [
        Ok(Drive::Driven { unread: Vec::new() }),
        Ok(Drive::Standby {
            unread: Vec::new(),
            driven_elsewhere: true,
        }),
        Err(anyhow!("the forge timed out")),
    ] {
        let batches = in_flight(&repo);
        batches.settle(&repo, &drive);
        assert_eq!(batches.lock().get(&repo), Some(&vec![1, 2]));
    }
}
