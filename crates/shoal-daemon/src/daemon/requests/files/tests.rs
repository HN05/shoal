use super::*;
use crate::daemon::{
    test_support::{manager, repository},
    workspace_files::Attacher,
};
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn long_file_listings_go_in_pages() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "receiver".into(), None, None, None)
        .await
        .unwrap();
    // More records than one frame holds.
    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| {
            for n in 0..1000 {
                let path = std::path::PathBuf::from(format!("/attachments/{n:0>64}/notes.md"));
                shoal_store::test_support::seeds::space_file(db, &id, "notes.md", &path)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let answer = handle(
        &manager,
        FileMethod::ListFiles {
            space: SpaceSelector::id(&workspace.id),
        },
        Caller::root(),
    )
    .await
    .unwrap();
    let Answer::Pages(Ok(pages)) = answer else {
        panic!("expected pages");
    };
    assert!(pages.len() > 1, "{} pages", pages.len());
    let listed: usize = pages
        .into_iter()
        .map(|page| {
            Vec::<crate::daemon::workspace_files::AttachedFile>::try_from(page)
                .unwrap()
                .len()
        })
        .sum();
    assert_eq!(listed, 1000);
}

#[tokio::test]
async fn deleting_by_name_needs_a_workspace() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "receiver".into(), None, None, None)
        .await
        .unwrap();
    let file = temp.path().join("notes.md");
    std::fs::write(&file, "plan").unwrap();
    manager
        .spaces
        .add_attached_files(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            vec![file.into()],
            &Attacher::User,
        )
        .await
        .unwrap();
    let refused = handle(
        &manager,
        FileMethod::RemoveFiles {
            space: None,
            names: vec!["notes.md".into()],
            ids: vec![],
        },
        Caller::root(),
    )
    .await;
    assert!(
        refused.is_err(),
        "deleting by name without a workspace was accepted"
    );
    assert_eq!(
        manager
            .spaces
            .attached_files(&SpaceSelector::id(&workspace.id))
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn a_chats_agent_lists_and_deletes_its_own_chats_files() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = crate::daemon::test_support::chat(&manager, "talk", "chat", Some(&repo), None).await;
    let token = manager.spaces.chat_scope(&chat.id).await.unwrap();
    for method in [
        FileMethod::ListFiles {
            space: SpaceSelector::id(&chat.id),
        },
        FileMethod::RemoveFiles {
            space: Some(SpaceSelector::id(&chat.id)),
            names: Vec::new(),
            ids: Vec::new(),
        },
    ] {
        let mut method = crate::protocol::Operation::File(method);
        crate::daemon::scope::authorize(&manager, Some(&token), &mut method)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_reader_adds_the_files_of_a_workspace_it_reads() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "audit".into(), None, None, None)
        .await
        .unwrap();
    let new = crate::daemon::chats::NewSpaceRecord {
        pooled: None,
        disposable: false,
        priority: None,
        name: "reader".into(),
        agent: "claude".into(),
        mode: "chat".into(),
        narrowing: Default::default(),
        origin: None,
        parent: shoal_ids::space_ids::SpaceId::root(),
    };
    let within = SpaceSelector::id(&workspace.id);
    let chat = manager
        .spaces
        .record_space_without_worktree(&*manager, Some(repo.id.clone().into()), new)
        .await
        .unwrap();
    (manager
        .spaces
        .read(&*manager, &chat.id, std::slice::from_ref(&within)))
    .await
    .unwrap();
    let token = manager.spaces.chat_scope(&chat.id).await.unwrap();
    // The reader only reads the workspace, which its scope does not reach.
    let mut method = crate::protocol::Operation::File(FileMethod::AddFilesFrom {
        space: within,
        to: SpaceSelector::id(&chat.id),
        names: Vec::new(),
        ids: Vec::new(),
    });
    crate::daemon::scope::authorize(&manager, Some(&token), &mut method)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_caller_another_machine_vouches_for_attaches_as_the_agent_it_names() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let like = manager
        .create_workspace(&repo.id, "like".into(), None, None, None)
        .await
        .unwrap();
    let mut caller = crate::daemon::test_support::vouched_admin(
        &manager,
        &like.id,
        shoal_protocol::config::permissions::Acting::Direct,
    )
    .await;
    // Its execution runs on the other machine, so only the vouch names it.
    let agent = Attacher::Agent {
        agent: "claude".into(),
        execution: shoal_ids::execution_ids::ExecutionId::generate(),
        session: None,
    };
    let mut vouched = (*caller.vouched.take().unwrap()).clone();
    vouched.agent = Some(agent.clone());
    caller.vouched = Some(std::sync::Arc::new(vouched));
    assert_eq!(manager.spaces.attacher(&*manager, &caller).await, agent);
    caller.vouched = None;
    assert_eq!(
        manager.spaces.attacher(&*manager, &caller).await,
        Attacher::User
    );
}

/// A removed top-level space's files are read through space 0, which a
/// command reaches once an approval granted it.
#[tokio::test]
async fn a_removed_top_level_space_s_files_take_a_grant_of_space_zero() {
    use crate::removal::{InspectionPolicy, UnsavedWork};

    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let removed = manager
        .create_workspace(&repo.id, "removed".into(), None, None, None)
        .await
        .unwrap();
    let lead = manager
        .create_workspace(&repo.id, "lead".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&removed.id);
    // Its files outlive it.
    let file = temp.path().join("notes.md");
    std::fs::write(&file, "plan").unwrap();
    (manager.spaces)
        .add_attached_files(&*manager, &selector, vec![file.into()], &Attacher::User)
        .await
        .unwrap();
    (manager.spaces.remove_selected(
        &*manager,
        &selector,
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    let narrowed = async |caller: &Caller| {
        let mut selector = selector.clone();
        narrow_to_removed(&manager, caller, &mut selector, Question::Control).await
    };
    let own = Caller::of_space(lead.id.clone());
    let refused = narrowed(&own).await.unwrap_err();
    assert!(format!("{refused:#}").contains("outside"), "{refused:#}");
    let granted = Caller {
        granted: Some(shoal_protocol::approvals::Grant {
            key: None,
            control: vec![shoal_ids::space_ids::SpaceId::root()],
            read: Vec::new(),
            ..Default::default()
        }),
        ..own
    };
    narrowed(&granted).await.unwrap();
}

/// A caller lists and reads the files of a workspace and a chat outside its
/// subtree as its `read_any_space` permission allows.
#[tokio::test]
async fn a_caller_lists_the_files_of_every_space_it_reads_a_chat_s_included() {
    use crate::daemon::test_support::{
        chat,
        readers::{NARROW, READING, allowed, workspace_beside_readers},
    };
    let (temp, manager) = manager().await;
    let top = workspace_beside_readers(&manager, temp.path()).await;
    let aside = chat(&manager, "aside", "chat", None, None).await;
    for space in [&top.id, &aside.id] {
        let list = || FileMethod::ListFiles {
            space: SpaceSelector::id(space),
        };
        assert!(allowed(&manager, READING, list()).await);
        assert!(!allowed(&manager, NARROW, list()).await);
    }
}

/// Attaching a file to a space the caller reads but does not control is
/// refused, naming who coordinates it.
#[tokio::test]
async fn attaching_a_file_to_a_read_space_names_its_coordinator() {
    use crate::daemon::test_support::readers::{READING, refusal, workspace_beside_readers};
    let (temp, manager) = manager().await;
    let top = workspace_beside_readers(&manager, temp.path()).await;
    let add = FileMethod::AddFiles {
        space: SpaceSelector::id(&top.id),
        files: Vec::new(),
    };
    let refused = refusal(&manager, READING, add).await.unwrap_or_default();
    assert!(refused.ends_with("the user coordinates it"), "{refused}");
}

/// It names no target, so that it stays on the caller's machine, yet a
/// CI job's task space here still refuses it.
#[tokio::test]
async fn attaching_a_file_to_a_ci_jobs_task_space_is_refused() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let task = (manager.spaces)
        .record_task(&repo.id, shoal_protocol::model::SpaceTask::CiJob)
        .await
        .unwrap();
    let file = temp.path().join("notes.md");
    std::fs::write(&file, "plan").unwrap();
    let add = FileMethod::AddFiles {
        space: SpaceSelector::id(task.id()),
        files: vec![file.into()],
    };
    let refused = handle(&manager, add, Caller::root()).await.err().unwrap();
    assert!(format!("{refused:#}").contains("task space"), "{refused:#}");
}
