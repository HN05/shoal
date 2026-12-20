use super::*;

#[test]
fn the_first_image_type_a_clipboard_offers_is_read() {
    let listed = "text/plain\nimage/jpeg\nimage/png\n";
    assert_eq!(offered_image(listed), Some(("image/png", "png")));
    assert_eq!(offered_image("text/plain\nUTF8_STRING\n"), None);
}

#[test]
fn applescript_data_reads_as_its_bytes() {
    let printed = "«data PNGf89504E47»\n";
    assert_eq!(
        applescript_data(printed),
        Some(vec![0x89, 0x50, 0x4e, 0x47])
    );
    assert_eq!(applescript_data("missing value"), None);
}
