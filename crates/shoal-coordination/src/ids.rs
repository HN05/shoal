use shoal_store::Key;

pub(crate) fn key(id: i64) -> Key {
    Key::new(format!("{id:020}"))
}
