use shoal_store::Key;

/// The key of the record numbered `id`, which sorts as the number does.
pub(crate) fn key(id: i64) -> Key {
    Key::new(format!("{id:020}"))
}
