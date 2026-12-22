use serde_json::json;

use super::*;

fn files(names: &[&str]) -> Content {
    let files = (names.iter().enumerate())
        .map(|(id, name)| json!({"id": id, "name": name, "path": "/tmp/file", "space": "8399cf16-eaf4-4b70-8fa5-d29d48557f96"}))
        .collect::<Vec<_>>();
    serde_json::from_value(json!({"section": "alert_files", "files": files})).unwrap()
}

#[test]
fn an_entry_keeps_only_the_entry_of_its_name() {
    let Ok(Content::AlertFiles { files }) = files(&["notes.md", "plan.md"]).entry("plan.md") else {
        panic!("a file named plan.md is an entry");
    };
    let names: Vec<&str> = files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(names, ["plan.md"]);
}

#[test]
fn a_missing_entry_answers_with_the_names_held() {
    let names = files(&["notes.md", "plan.md"])
        .entry("todo.md")
        .unwrap_err();
    assert_eq!(names, ["notes.md", "plan.md"]);
    let unnamed = Content::Queue {
        entries: Vec::new(),
    };
    assert_eq!(unnamed.entry("one").unwrap_err(), Vec::<String>::new());
}
