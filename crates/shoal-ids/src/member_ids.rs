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
