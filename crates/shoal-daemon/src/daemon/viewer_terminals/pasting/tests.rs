use super::*;
use crate::daemon::{
    test_support::{manager, repository},
    workspace_files::Attacher,
};
use crate::model::Workspace;

async fn workspace(temp: &tempfile::TempDir, manager: &Manager, name: &str) -> Workspace {
    let checkout = repository(temp.path(), name);
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    manager
        .create_workspace(&repo.id, name.into(), None, None, None)
        .await
        .unwrap()
}

async fn attached(temp: &tempfile::TempDir, manager: &Manager, space: &SpaceId) -> AttachedFile {
    let image = temp.path().join("screenshot.png");
    std::fs::write(&image, b"png").unwrap();
    let selector = SpaceSelector::id(space);
    (manager.spaces)
        .add_attached_files(manager, &selector, vec![image.into()], &Attacher::User)
        .await
        .unwrap()
        .remove(0)
}

fn notice(pasted: &Pasted) -> String {
    match pasted {
        Pasted::Notice(line) => String::from_utf8_lossy(line).into_owned(),
        Pasted::Typed(keys) => panic!("typed {:?}", String::from_utf8_lossy(keys)),
    }
}

#[tokio::test]
async fn a_file_of_the_viewed_space_types_its_copys_path_as_a_paste() {
    let (temp, manager) = manager().await;
    let viewed = workspace(&temp, &manager, "viewed").await;
    let file = attached(&temp, &manager, &viewed.id).await;
    let pastes = Pastes::from_space(manager.clone(), viewed.id.clone());
    let path = file.path().unwrap().to_str().unwrap();
    let typed = format!("\x1b[200~{path}\x1b[201~").into_bytes();
    assert_eq!(pastes.paste(file.id).await, Pasted::Typed(typed));
}

#[tokio::test]
async fn a_file_of_another_space_types_nothing_and_tells_the_viewer() {
    let (temp, manager) = manager().await;
    let viewed = workspace(&temp, &manager, "viewed").await;
    let other = workspace(&temp, &manager, "other").await;
    let file = attached(&temp, &manager, &other.id).await;
    let pastes = Pastes::from_space(manager.clone(), viewed.id.clone());
    let notice = notice(&pastes.paste(file.id).await);
    assert!(notice.contains("no attached file"), "{notice}");
}

#[tokio::test]
async fn a_demo_types_no_pasted_file() {
    let notice = notice(&Pastes::none().paste(1).await);
    assert!(notice.contains("demo"), "{notice}");
}

#[tokio::test]
async fn a_file_kept_on_another_machine_types_nothing() {
    let (temp, manager) = manager().await;
    let viewed = workspace(&temp, &manager, "viewed").await;
    let mut file = attached(&temp, &manager, &viewed.id).await;
    file.copy.kept_on("laptop");
    let notice = notice(&pasted(Ok(file)));
    assert!(notice.contains("laptop"), "{notice}");
}

#[test]
fn a_path_is_typed_escaped_as_a_terminal_drops_it() {
    let path = b"/repo/.attachments/Screenshot 2026-12-20 at 10.00.00 (2).png";
    let typed = escaped(path);
    let expected = "/repo/.attachments/Screenshot\\ 2026-12-20\\ at\\ 10.00.00\\ \\(2\\).png";
    assert_eq!(String::from_utf8(typed).unwrap(), expected);
}
