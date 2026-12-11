use super::*;

const ID: &str = "4f3c2b1a0e9d";

#[test]
fn docker_s_scope_names_the_container() {
    let cgroups = format!("0::/system.slice/docker-{ID}.scope\n");
    assert_eq!(
        container_cgroup(&cgroups, ID),
        Some(format!("/system.slice/docker-{ID}.scope").as_str())
    );
}

#[test]
fn podman_s_scope_holds_its_inner_cgroup() {
    let cgroups = format!("0::/machine.slice/libpod-{ID}.scope/container\n");
    assert_eq!(
        container_cgroup(&cgroups, ID),
        Some(format!("/machine.slice/libpod-{ID}.scope").as_str())
    );
}

#[test]
fn a_cgroup_that_names_another_container_or_none_is_not_its() {
    // A runtime in a VM reports a PID that names another process here.
    assert_eq!(
        container_cgroup("0::/user.slice/session-2.scope\n", ID),
        None
    );
    // cgroup v1 only.
    let v1 = format!("4:memory:/docker/{ID}\n");
    assert_eq!(container_cgroup(&v1, ID), None);
}
