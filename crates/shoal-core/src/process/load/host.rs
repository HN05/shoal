pub(super) fn port() -> libc::mach_port_t {
    static HOST: std::sync::OnceLock<libc::mach_port_t> = std::sync::OnceLock::new();
    #[expect(
        deprecated,
        reason = "libc keeps the native ABI; a new dependency for one call is not worth it"
    )]
    *HOST.get_or_init(|| unsafe { libc::mach_host_self() })
}
