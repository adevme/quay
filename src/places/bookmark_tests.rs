use super::*;
use std::fs;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("quay-bookmarks-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn add(f: &Path, p: &str) -> std::io::Result<Vec<PathBuf>> {
    change_file(f, |list| list.push(p.into()))
}

#[test]
fn a_change_keeps_bookmarks_saved_by_another_quay() {
    let d = scratch("two");
    let f = d.join("quay/bookmarks");
    add(&f, "/one").unwrap();
    fs::write(&f, "/one\n/from another window\n").unwrap();
    let list = add(&f, "/two").unwrap();
    let want = ["/one", "/from another window", "/two"].map(PathBuf::from);
    assert_eq!(list, want);
    assert_eq!(read_bookmarks(&f).unwrap(), want);
    let list = change_file(&f, |l| l.retain(|p| p != Path::new("/one"))).unwrap();
    assert_eq!(list, want[1..]);
    assert_eq!(fs::read_dir(d.join("quay")).unwrap().count(), 1);
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn an_unreadable_file_is_left_alone() {
    let d = scratch("unreadable");
    let f = d.join("bookmarks");
    fs::write(&f, b"/one\n/caf\xe9\n").unwrap();
    assert!(add(&f, "/two").is_err());
    assert_eq!(fs::read(&f).unwrap(), b"/one\n/caf\xe9\n");
    fs::remove_dir_all(d).unwrap();
}

#[cfg(unix)]
#[test]
fn a_linked_file_stays_a_link() {
    let d = scratch("link");
    fs::write(d.join("dotfile"), "/one\n").unwrap();
    std::os::unix::fs::symlink(d.join("dotfile"), d.join("bookmarks")).unwrap();
    add(&d.join("bookmarks"), "/two").unwrap();
    assert!(d.join("bookmarks").is_symlink());
    assert_eq!(
        fs::read_to_string(d.join("dotfile")).unwrap(),
        "/one\n/two\n"
    );
    fs::remove_dir_all(d).unwrap();
}
