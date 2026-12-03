use super::*;

#[test]
fn the_machine_s_own_work_goes_below_the_system_space() {
    for work in [MachineWork::CiJob, MachineWork::SeedBuild] {
        assert_eq!(work.parent(), SpaceId::system(), "{work:?}");
    }
}
