use super::*;

#[test]
fn the_context_names_each_path_left_out_and_why() {
    let recorded = RecordedToolEdit {
        mixed: Vec::new(),
        left_out: LeftOut {
            cache_dirs: vec!["target-opt1".into()],
            large_files: vec!["data/dump.bin".into()],
        },
    };

    let context = context(&recorded).unwrap();

    assert!(context.contains("target-opt1/ (build output"), "{context}");
    assert!(
        context.contains("data/dump.bin (over 100 MiB)"),
        "{context}"
    );
    assert!(!context.contains("shoal edits claim"), "{context}");
}

#[test]
fn nothing_to_ask_or_tell_prints_no_context() {
    assert_eq!(context(&RecordedToolEdit::default()), None);
}
