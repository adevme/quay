use super::*;
use std::sync::mpsc;
use std::time::Duration;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("quay-failure-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("from/a")).unwrap();
    fs::create_dir_all(d.join("to")).unwrap();
    fs::write(d.join("from/a/file"), b"data").unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(d.join("from/a/pipe"))
        .status()
        .unwrap();
    assert!(made.success());
    d
}

fn within_ten_seconds<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(f()));
    rx.recv_timeout(Duration::from_secs(10))
        .expect("still running")
}

#[test]
fn a_pipe_stops_the_copy_instead_of_hanging_it() {
    let d = scratch("pipe");
    let (src, dest) = (d.join("from/a"), d.join("to"));
    let r = within_ten_seconds(move || {
        let p = Progress::default();
        transfer(&[src], &dest, false, Conflict::KeepBoth, &p).map(|_| ())
    });
    assert_eq!(
        r.unwrap_err(),
        "a: \"pipe\" is a pipe, socket or device and can't be copied"
    );
    assert_eq!(fs::read_dir(d.join("to")).unwrap().count(), 0);
    assert_eq!(fs::read(d.join("from/a/file")).unwrap(), b"data");
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_failed_move_back_leaves_nothing_half_done() {
    let d = scratch("back");
    let (from, to) = (d.join("from/a"), d.join("to/a"));
    let r = within_ten_seconds(move || copy_whole(&from, &to));
    assert!(r.is_err());
    assert_eq!(fs::read_dir(d.join("to")).unwrap().count(), 0);
    assert_eq!(fs::read(d.join("from/a/file")).unwrap(), b"data");
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn copying_never_overwrites_a_file_that_is_already_there() {
    let d = scratch("clobber");
    let kept = d.join("to/file");
    fs::write(&kept, b"keep me").unwrap();
    let p = Progress::default();
    let e = copy_file(&d.join("from/a/file"), &kept, &p).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&kept).unwrap(), b"keep me");
    fs::remove_dir_all(d).unwrap();
}
