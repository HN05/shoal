use std::path::PathBuf;

use super::*;

#[test]
fn attachments_and_the_bodys_references_to_them_resolve_in_the_directory() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("shot.png"), "png").unwrap();
    let attachment = Attachment {
        path: PathBuf::from("shot.png"),
        alt: None,
    };
    let body = Some("See ![login](shot.png).".to_owned());

    let (body, attachments) = content(Some(directory.path()), body, vec![attachment]).unwrap();

    let path = directory.path().join("shot.png");
    assert_eq!(attachments[0].path, path);
    let resolved = format!("See ![login](<{}>).", path.display());
    assert_eq!(body.as_deref(), Some(resolved.as_str()));
}
