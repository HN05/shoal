crate::macros::text_id!(
    /// The ID the hub gives a machine or device when it pairs. Shoal
    /// addresses machines by it, never by their names, which may repeat.
    MemberId
);

crate::macros::number!(
    /// The number the hub gives a machine or device when it records it,
    /// which selects it as a space's number does; 0 for none.
    MemberNumber(u32)
);

impl MemberNumber {
    /// Whether `selector` is made only of digits, so it selects a member by
    /// its number and never by a name.
    pub fn selects(selector: &str) -> bool {
        !selector.is_empty() && selector.bytes().all(|byte| byte.is_ascii_digit())
    }
}
