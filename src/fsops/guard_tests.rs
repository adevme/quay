use super::*;
use std::os::unix::fs::symlink;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("quay-guard-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("a/sub")).unwrap();
    fs::write(d.join("a/file"), b"data").unwrap();
    d
}

fn put(src: &Path, dest: &Path, cut: bool) -> Result<Vec<Moved>, String> {
    let p = Progress::default();
    transfer(&[src.to_path_buf()], dest, cut, Conflict::KeepBoth, &p)
}

#[test]
fn a_folder_cannot_go_inside_itself_through_a_link() {
    let d = scratch("link");
    symlink(d.join("a/sub"), d.join("shortcut")).unwrap();
    for cut in [false, true] {
        let e = put(&d.join("a"), &d.join("shortcut"), cut).err().unwrap();
        assert_eq!(e, "Can't put \"a\" inside itself");
    }
    assert_eq!(fs::read(d.join("a/file")).unwrap(), b"data");
    assert_eq!(fs::read_dir(d.join("a/sub")).unwrap().count(), 0);
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_link_can_go_inside_the_folder_it_points_to() {
    let d = scratch("into-target");
    symlink(d.join("a"), d.join("shortcut")).unwrap();
    assert!(put(&d.join("shortcut"), &d.join("a/sub"), true).is_ok());
    assert_eq!(
        fs::read_link(d.join("a/sub/shortcut")).unwrap(),
        d.join("a")
    );
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_folder_can_go_beside_one_with_a_longer_name() {
    let d = scratch("sibling");
    fs::create_dir(d.join("a-more")).unwrap();
    assert!(put(&d.join("a"), &d.join("a-more"), false).is_ok());
    assert!(d.join("a-more/a/sub").is_dir());
    fs::remove_dir_all(d).unwrap();
}
