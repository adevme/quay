use crate::fsops::{Entry, kind_of};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const LOCAL_FS: &[&str] = &[
    "ext2", "ext3", "ext4", "btrfs", "xfs", "f2fs", "vfat", "exfat", "ntfs", "ntfs3", "fuseblk",
    "tmpfs", "zfs", "jfs", "reiserfs", "bcachefs",
];

struct Can {
    top: Option<PathBuf>,
    dir: PathBuf,
}

fn uid() -> u32 {
    use std::os::unix::fs::MetadataExt;
    dirs::home_dir()
        .and_then(|h| fs::metadata(h).ok())
        .map(|m| m.uid())
        .unwrap_or(1000)
}

fn cans() -> Vec<Can> {
    let mut v = Vec::new();
    if let Some(d) = dirs::data_dir() {
        v.push(Can {
            top: None,
            dir: d.join("Trash"),
        });
    }
    let uid = uid();
    let Ok(mounts) = fs::read_to_string("/proc/mounts") else {
        return v;
    };
    for line in mounts.lines() {
        let mut it = line.split_whitespace();
        let (Some(_), Some(mp), Some(fstype)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        if !LOCAL_FS.contains(&fstype) || mp.starts_with("/proc") || mp.starts_with("/sys") {
            continue;
        }
        let top = PathBuf::from(mp.replace("\\040", " "));
        for dir in [
            top.join(format!(".Trash-{uid}")),
            top.join(".Trash").join(uid.to_string()),
        ] {
            if dir.join("info").is_dir() {
                v.push(Can {
                    top: Some(top.clone()),
                    dir,
                });
            }
        }
    }
    v
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(n) =
                u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("x"), 16)
        {
            out.push(n);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn on_drive(path: PathBuf, top: &Path) -> Option<PathBuf> {
    if path
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        return None;
    }
    if path.is_relative() {
        return Some(top.join(path));
    }
    path.starts_with(top).then_some(path)
}

fn read_info(p: &Path, top: Option<&Path>) -> Option<(PathBuf, Option<SystemTime>)> {
    let s = fs::read_to_string(p).ok()?;
    let mut orig = None;
    let mut when = None;
    for l in s.lines() {
        if let Some(v) = l.strip_prefix("Path=") {
            let path = PathBuf::from(decode(v.trim()));
            orig = match top {
                Some(t) => on_drive(path, t),
                None => Some(path),
            };
        } else if let Some(v) = l.strip_prefix("DeletionDate=") {
            when = chrono::NaiveDateTime::parse_from_str(v.trim(), "%Y-%m-%dT%H:%M:%S")
                .ok()
                .and_then(|d| d.and_local_timezone(chrono::Local).single())
                .map(SystemTime::from);
        }
    }
    Some((orig?, when))
}

pub fn mtime() -> Option<SystemTime> {
    cans()
        .iter()
        .filter_map(|c| {
            fs::metadata(c.dir.join("info"))
                .and_then(|m| m.modified())
                .ok()
        })
        .max()
}

pub fn list() -> Result<Vec<Entry>, String> {
    let mut jobs: Vec<(PathBuf, Option<PathBuf>, PathBuf)> = Vec::new();
    for can in cans() {
        let Ok(rd) = fs::read_dir(can.dir.join("info")) else {
            continue;
        };
        for f in rd.flatten() {
            jobs.push((f.path(), can.top.clone(), can.dir.clone()));
        }
    }
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(16);
    let chunk = jobs.len().div_ceil(threads).max(1);
    let parts: Vec<Vec<(PathBuf, String, Entry)>> = std::thread::scope(|s| {
        let hs: Vec<_> = jobs
            .chunks(chunk)
            .map(|c| {
                s.spawn(move || {
                    c.iter()
                        .filter_map(|(i, t, d)| one(i, t.as_deref(), d))
                        .collect()
                })
            })
            .collect();
        hs.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    let mut out = Vec::with_capacity(jobs.len());
    let mut seen = std::collections::HashMap::<String, usize>::new();
    for (_, base, mut e) in parts.into_iter().flatten() {
        let n = seen.entry(base.clone()).or_insert(0);
        *n += 1;
        if *n > 1 {
            e.name = format!("{base} ({n})");
            e.lower = e.name.to_lowercase();
        }
        out.push(e);
    }
    Ok(out)
}

fn one(info: &Path, top: Option<&Path>, dir: &Path) -> Option<(PathBuf, String, Entry)> {
    let stem = info.file_name()?.to_str()?.strip_suffix(".trashinfo")?;
    let file = dir.join("files").join(stem);
    let md = fs::symlink_metadata(&file).ok()?;
    let (orig, when) = read_info(info, top)?;
    let base = orig
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| stem.to_string());
    let is_dir = md.is_dir();
    let e = Entry {
        lower: base.to_lowercase(),
        kind: kind_of(&base, is_dir),
        name: base.clone(),
        path: orig,
        is_dir,
        is_link: md.file_type().is_symlink(),
        size: if is_dir { 0 } else { md.len() },
        modified: when,
        hidden: false,
        trash_id: Some(info.as_os_str().to_os_string()),
    };
    Some((file, base, e))
}

fn file_for(info: &Path) -> Option<PathBuf> {
    let stem = info.file_name()?.to_str()?.strip_suffix(".trashinfo")?;
    Some(info.parent()?.parent()?.join("files").join(stem))
}

fn top_for(info: &Path) -> Option<PathBuf> {
    let can = info.parent()?.parent()?;
    let home = dirs::data_dir()?.join("Trash");
    if can == home {
        return None;
    }
    let up = can.parent()?;
    if up.file_name().and_then(|n| n.to_str()) == Some(".Trash") {
        up.parent().map(Path::to_path_buf)
    } else {
        Some(up.to_path_buf())
    }
}

pub fn restore(ids: &[std::ffi::OsString]) -> Result<usize, String> {
    let mut n = 0;
    for id in ids {
        let info = Path::new(id);
        let file = file_for(info).ok_or("Bad trash entry")?;
        let (orig, _) = read_info(info, top_for(info).as_deref()).ok_or("Bad trash entry")?;
        if fs::symlink_metadata(&orig).is_ok() {
            return Err(format!("{} already exists", orig.display()));
        }
        if let Some(p) = orig.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        crate::fsops::move_back(&file, &orig)?;
        let _ = fs::remove_file(info);
        n += 1;
    }
    Ok(n)
}

pub fn purge(ids: Option<&[std::ffi::OsString]>) -> Result<usize, String> {
    let ids: Vec<std::ffi::OsString> = match ids {
        Some(i) => i.to_vec(),
        None => list()?.into_iter().filter_map(|e| e.trash_id).collect(),
    };
    for id in &ids {
        let info = Path::new(id);
        if let Some(file) = file_for(info)
            && let Ok(md) = fs::symlink_metadata(&file)
        {
            let r = if md.is_dir() {
                fs::remove_dir_all(&file)
            } else {
                fs::remove_file(&file)
            };
            r.map_err(|e| e.to_string())?;
        }
        let _ = fs::remove_file(info);
    }
    Ok(ids.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(tag: &str, path: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("quay-test-{}-{tag}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("x.trashinfo");
        fs::write(
            &p,
            format!("[Trash Info]\nPath={path}\nDeletionDate=2026-01-01T00:00:00\n"),
        )
        .unwrap();
        p
    }

    fn orig(tag: &str, path: &str, top: Option<&Path>) -> Option<PathBuf> {
        let p = info(tag, path);
        let r = read_info(&p, top).map(|(o, _)| o);
        let _ = fs::remove_dir_all(p.parent().unwrap());
        r
    }

    #[test]
    fn drive_trash_keeps_relative_paths_on_the_drive() {
        let top = Path::new("/run/media/u/stick");
        assert_eq!(
            orig("rel", "docs/a%20b.txt", Some(top)),
            Some(top.join("docs/a b.txt"))
        );
        assert_eq!(
            orig("abs-in", "/run/media/u/stick/a.txt", Some(top)),
            Some(top.join("a.txt"))
        );
    }

    #[test]
    fn drive_trash_rejects_paths_off_the_drive() {
        let top = Path::new("/run/media/u/stick");
        assert_eq!(
            orig("abs", "/home/u/.config/autostart/x.desktop", Some(top)),
            None
        );
        assert_eq!(orig("dots", "../../../home/u/.bashrc", Some(top)), None);
        assert_eq!(
            orig("abs-dots", "/run/media/u/stick/../../x", Some(top)),
            None
        );
    }

    #[test]
    fn home_trash_accepts_absolute_paths() {
        assert_eq!(
            orig("home", "/home/u/a.txt", None),
            Some(PathBuf::from("/home/u/a.txt"))
        );
    }
}
