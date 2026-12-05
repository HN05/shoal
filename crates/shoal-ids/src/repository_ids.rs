crate::macros::text_id!(
    /// The ID of a registered repository. It is never a name, path or
    /// source, which a selector resolves to a repository.
    RepositoryId
);

crate::macros::number!(
    /// The number of a registered repository, from the sequence its hub
    /// holds, else its machine's: one origin has one number across the
    /// hub's machines.
    RepositoryNumber(u32)
);

impl RepositoryNumber {
    /// Whether `selector` is made only of digits, so it selects a
    /// repository by its number and never by a name or path.
    pub fn selects(selector: &str) -> bool {
        !selector.is_empty() && selector.bytes().all(|byte| byte.is_ascii_digit())
    }
}
