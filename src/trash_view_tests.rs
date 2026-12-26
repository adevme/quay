use super::*;

fn entry(name: &str, original: &str, trash_id: Option<&str>) -> Entry {
    Entry {
        name: name.into(),
        lower: name.to_lowercase(),
        path: original.into(),
        is_dir: false,
        is_link: false,
        size: 1,
        modified: None,
        hidden: false,
        kind: Kind::Text,
        trash_id: trash_id.map(Into::into),
    }
}

fn window(entries: Vec<Entry>, selected: &[&str]) -> Win {
    let mut w = Win::new(fsops::trash_path(), 1);
    w.selected = selected.iter().map(|s| s.to_string()).collect();
    w.entries = entries;
    w.refilter();
    w
}

fn trashed() -> Vec<Entry> {
    vec![
        entry("a.txt", "/docs/a.txt", Some("first")),
        entry("a.txt (2)", "/docs/a.txt", Some("second")),
    ]
}

#[test]
fn a_trashed_item_never_stands_for_the_file_at_its_old_path() {
    let mut w = window(trashed(), &["a.txt"]);
    assert!(w.live_paths().is_empty());
    w.restore_first();
    assert!(w.status.is_some());
}

#[test]
fn deleting_from_the_trash_keeps_to_the_items_that_were_asked_about() {
    let mut w = window(trashed(), &["a.txt (2)"]);
    w.confirm = w.doomed();
    w.entries = vec![
        entry("a.txt", "/docs/a.txt", Some("newer")),
        entry("a.txt (2)", "/docs/a.txt", Some("first")),
        entry("a.txt (3)", "/docs/a.txt", Some("second")),
    ];
    w.refilter();
    let Some(Doomed::Trashed(names, ids)) = &w.confirm else {
        panic!("not a trash delete");
    };
    assert_eq!(names, &["a.txt (2)"]);
    assert_eq!(ids, &["second"]);
}

#[test]
fn ordinary_files_are_still_moved_copied_and_deleted_by_path() {
    let w = window(vec![entry("b.txt", "/docs/b.txt", None)], &["b.txt"]);
    assert_eq!(w.live_paths(), [PathBuf::from("/docs/b.txt")]);
    assert!(matches!(w.doomed(), Some(Doomed::Files(p)) if p == [PathBuf::from("/docs/b.txt")]));
    assert!(window(Vec::new(), &[]).doomed().is_none());
}

#[test]
fn the_question_names_what_will_go() {
    assert_eq!(Doomed::AllTrash.label(), "everything in the Trash");
    assert_eq!(
        Doomed::Files(vec!["/docs/b.txt".into()]).label(),
        "\"b.txt\""
    );
    let w = window(trashed(), &["a.txt", "a.txt (2)"]);
    assert_eq!(w.doomed().unwrap().label(), "2 items");
}
