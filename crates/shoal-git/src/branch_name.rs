use shoal_refs::BranchName;

/// Git cannot store both `topic` and `topic/fix` as branch names.
/// If `topic` exists, only a suffix on `topic` can resolve the conflict.
pub fn allocate(name: &str, taken: &[BranchName]) -> BranchName {
    let mut prefix = String::new();
    let mut components = name.split('/').peekable();
    while let Some(component) = components.next() {
        let base = format!("{prefix}{component}");
        let mut candidate = base.clone();
        let mut suffix = 2_u64;
        let last = components.peek().is_none();
        while (last && shoal_refs::is_reserved_branch_name(&candidate))
            || taken.iter().any(|existing| {
                *existing == candidate
                    || (last && existing.as_str().starts_with(&format!("{candidate}/")))
            })
        {
            candidate = format!("{base}-{suffix}");
            suffix += 1;
        }
        prefix = candidate;
        if !last {
            prefix.push('/');
        }
    }
    prefix.into()
}
