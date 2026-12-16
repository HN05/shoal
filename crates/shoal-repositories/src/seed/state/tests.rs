use super::*;

#[test]
fn running_seed_containers_count_together_until_each_is_gone() {
    let seeds = Seeds::default();
    let (first, second) = (
        RepositoryId::from("r1".to_owned()),
        RepositoryId::from("r2".to_owned()),
    );
    seeds.record_container_memory(&first, Some(300));
    seeds.record_container_memory(&second, Some(200));
    seeds.record_container_memory(&first, Some(400));
    assert_eq!(seeds.container_memory(), 600);
    seeds.record_container_memory(&first, None);
    assert_eq!(seeds.container_memory(), 200);
}
