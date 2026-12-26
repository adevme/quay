use super::*;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("quay-attrs-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("from/keys/locked")).unwrap();
    fs::create_dir_all(d.join("to")).unwrap();
    fs::write(d.join("from/keys/locked/id"), b"secret").unwrap();
    chmod(&d.join("from/keys/locked"), 0o500);
    chmod(&d.join("from/keys"), 0o750);
    d
}

fn chmod(p: &Path, mode: u32) {
    fs::set_permissions(p, fs::Permissions::from_mode(mode)).unwrap();
}

fn mode(p: &Path) -> u32 {
    fs::metadata(p).unwrap().permissions().mode() & 0o777
}

fn clean(d: &Path) {
    for p in ["from/keys/locked", "to/keys/locked"] {
        if d.join(p).exists() {
            chmod(&d.join(p), 0o700);
        }
    }
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn copied_folders_keep_their_permissions_and_dates() {
    let d = scratch("keep");
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::open(d.join("from/keys"))
        .unwrap()
        .set_modified(old)
        .unwrap();
    let p = Progress::default();
    let r = transfer(
        &[d.join("from/keys")],
        &d.join("to"),
        false,
        Conflict::KeepBoth,
        &p,
    );
    assert!(r.is_ok());
    assert_eq!(mode(&d.join("to/keys")), 0o750);
    assert_eq!(mode(&d.join("to/keys/locked")), 0o500);
    assert_eq!(fs::read(d.join("to/keys/locked/id")).unwrap(), b"secret");
    let copied = fs::metadata(d.join("to/keys")).unwrap().modified().unwrap();
    assert_eq!(copied, old);
    clean(&d);
}

#[test]
fn a_failed_copy_can_still_be_cleaned_up() {
    let d = scratch("fail");
    let unreadable = d.join("from/keys/unreadable");
    fs::write(&unreadable, b"x").unwrap();
    chmod(&unreadable, 0o000);
    if fs::File::open(&unreadable).is_err() {
        let p = Progress::default();
        let r = transfer(
            &[d.join("from/keys")],
            &d.join("to"),
            false,
            Conflict::KeepBoth,
            &p,
        );
        assert!(r.is_err());
        assert!(!d.join("to/keys").exists());
    }
    clean(&d);
}
