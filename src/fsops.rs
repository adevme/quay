use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Image,
    Audio,
    Video,
    Archive,
    Code,
    Text,
    Document,
    Exec,
    Other,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Folder => "Folder",
            Kind::Image => "Image",
            Kind::Audio => "Audio",
            Kind::Video => "Video",
            Kind::Archive => "Archive",
            Kind::Code => "Source code",
            Kind::Text => "Text",
            Kind::Document => "Document",
            Kind::Exec => "Program",
            Kind::Other => "File",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub lower: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_link: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub hidden: bool,
    pub kind: Kind,
    pub trash_id: Option<std::ffi::OsString>,
}

pub fn kind_of(name: &str, is_dir: bool) -> Kind {
    if is_dir {
        return Kind::Folder;
    }
    let ext = match name.rsplit_once('.') {
        Some((_, e)) => e.to_ascii_lowercase(),
        None => return Kind::Other,
    };
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "tif" | "tiff"
        | "heic" | "avif" => Kind::Image,
        "mp3" | "flac" | "wav" | "ogg" | "opus" | "m4a" | "aac" | "aif" | "aiff" | "wma"
        | "mid" | "midi" | "flp" => Kind::Audio,
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "wmv" | "flv" | "ts" => Kind::Video,
        "zip" | "tar" | "gz" | "xz" | "zst" | "bz2" | "7z" | "rar" | "tgz" | "iso" | "deb"
        | "rpm" | "apk" => Kind::Archive,
        "rs" | "c" | "h" | "cpp" | "hpp" | "cc" | "cs" | "go" | "js" | "ts_" | "tsx" | "jsx"
        | "html" | "css" | "json" | "toml" | "yaml" | "yml" | "sh" | "zsh" | "lua" | "sql"
        | "xml" | "java" | "kt" | "swift" | "rb" | "php" | "ps1" | "bat" => Kind::Code,
        "txt" | "md" | "log" | "ini" | "conf" | "cfg" | "csv" | "srt" | "lrc" => Kind::Text,
        "pdf" | "doc" | "docx" | "odt" | "xls" | "xlsx" | "ods" | "ppt" | "pptx" | "odp"
        | "epub" | "rtf" => Kind::Document,
        "exe" | "msi" | "appimage" | "run" | "dll" | "so" => Kind::Exec,
        _ => Kind::Other,
    }
}

#[cfg(windows)]
fn is_hidden(name: &str, md: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    name.starts_with('.') || md.file_attributes() & 0x2 != 0
}

#[cfg(not(windows))]
fn is_hidden(name: &str, _md: &fs::Metadata) -> bool {
    name.starts_with('.')
}

pub fn list_dir(path: &Path) -> Result<Vec<Entry>, String> {
    if is_trash(path) {
        return list_trash();
    }
    let rd = fs::read_dir(path).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(256);
    for de in rd.flatten() {
        let name = de.file_name().to_string_lossy().into_owned();
        let p = de.path();
        let Ok(lmd) = de.metadata() else { continue };
        let is_link = lmd.file_type().is_symlink();
        let md = if is_link {
            fs::metadata(&p).unwrap_or(lmd)
        } else {
            lmd
        };
        let is_dir = md.is_dir();
        let hidden = is_hidden(&name, &md);
        out.push(Entry {
            lower: name.to_lowercase(),
            kind: kind_of(&name, is_dir),
            name,
            path: p,
            is_dir,
            is_link,
            size: if is_dir { 0 } else { md.len() },
            modified: md.modified().ok(),
            hidden,
            trash_id: None,
        });
    }
    Ok(out)
}

pub fn dir_mtime(path: &Path) -> Option<SystemTime> {
    if is_trash(path) {
        return trash_mtime();
    }
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

pub fn unique_name(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() && fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let (stem, ext) = split_ext(name);
    for n in 1.. {
        let candidate = if n == 1 {
            format!("{stem} (copy){ext}")
        } else {
            format!("{stem} (copy {n}){ext}")
        };
        let p = dir.join(candidate);
        if fs::symlink_metadata(&p).is_err() {
            return p;
        }
    }
    unreachable!()
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

fn guard_into_self(src: &Path, dest: &Path) -> Result<(), String> {
    if dest.starts_with(src) {
        return Err(format!(
            "Can't put \"{}\" inside itself",
            src.file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default()
        ));
    }
    Ok(())
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "item".into())
}

fn remove(p: &Path) -> std::io::Result<()> {
    let md = fs::symlink_metadata(p)?;
    if md.is_dir() {
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    }
}

pub fn trash(paths: &[PathBuf]) -> Result<usize, String> {
    trash::delete_all(paths).map_err(|e| e.to_string())?;
    Ok(paths.len())
}

pub fn delete(paths: &[PathBuf]) -> Result<usize, String> {
    for p in paths {
        remove(p).map_err(|e| format!("{}: {e}", file_name(p)))?;
    }
    Ok(paths.len())
}

pub fn rename(path: &Path, new_name: &str) -> Result<String, String> {
    let new_name = new_name.trim();
    if new_name.is_empty() || new_name.contains('/') || (cfg!(windows) && new_name.contains('\\')) {
        return Err("Invalid name".into());
    }
    let dir = path.parent().ok_or("No parent folder")?;
    let target = dir.join(new_name);
    if target != path && fs::symlink_metadata(&target).is_ok() {
        return Err(format!("\"{new_name}\" already exists"));
    }
    fs::rename(path, &target).map_err(|e| e.to_string())?;
    Ok(new_name.to_string())
}

pub fn new_folder(dir: &Path) -> Result<String, String> {
    let mut name = "New Folder".to_string();
    let mut n = 2;
    while fs::symlink_metadata(dir.join(&name)).is_ok() {
        name = format!("New Folder {n}");
        n += 1;
    }
    fs::create_dir(dir.join(&name)).map_err(|e| e.to_string())?;
    Ok(name)
}

pub fn human_size(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if v < 10.0 {
        format!("{v:.1} {}", U[i])
    } else {
        format!("{v:.0} {}", U[i])
    }
}

pub fn human_time(t: Option<SystemTime>) -> String {
    use chrono::{DateTime, Local};
    let Some(t) = t else { return String::new() };
    let dt: DateTime<Local> = t.into();
    let now = Local::now();
    if dt.date_naive() == now.date_naive() {
        format!("Today {}", dt.format("%H:%M"))
    } else if (now.date_naive() - dt.date_naive()).num_days() == 1 {
        format!("Yesterday {}", dt.format("%H:%M"))
    } else {
        dt.format("%d %b %Y %H:%M").to_string()
    }
}

pub fn open_terminal(dir: &Path) -> Result<(), String> {
    use std::process::Command;
    #[cfg(not(windows))]
    use std::process::Stdio;
    #[cfg(windows)]
    {
        if Command::new("wt.exe").arg("-d").arg(dir).spawn().is_ok() {
            return Ok(());
        }
        Command::new("cmd")
            .args(["/C", "start", "cmd"])
            .current_dir(dir)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let mut list: Vec<String> = Vec::new();
        if let Ok(t) = std::env::var("TERMINAL") {
            list.push(t);
        }
        for t in [
            "foot",
            "kitty",
            "alacritty",
            "wezterm",
            "ghostty",
            "gnome-terminal",
            "konsole",
            "xfce4-terminal",
            "xterm",
        ] {
            list.push(t.into());
        }
        for t in list {
            if Command::new(&t)
                .current_dir(dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .is_ok()
            {
                return Ok(());
            }
        }
        Err("No terminal found (set $TERMINAL)".into())
    }
}

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub written: AtomicU64,
    pub files: AtomicUsize,
    pub files_total: AtomicUsize,
    pub counted: AtomicBool,
    pub items: AtomicUsize,
    pub cancel: AtomicBool,
    pub current: Mutex<PathBuf>,
}

impl Progress {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn advance(&self, (files, bytes): (usize, u64)) {
        self.files.fetch_add(files, Ordering::Relaxed);
        self.done.fetch_add(bytes, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conflict {
    KeepBoth,
    Replace,
    Skip,
}

pub struct Moved {
    pub from: PathBuf,
    pub to: PathBuf,
}

pub fn clashes(srcs: &[PathBuf], dest: &Path) -> Vec<String> {
    srcs.iter()
        .filter(|s| s.parent() != Some(dest))
        .map(|s| file_name(s))
        .filter(|n| fs::symlink_metadata(dest.join(n)).is_ok())
        .collect()
}

fn tree_size(path: &Path, p: &Progress) -> (usize, u64) {
    if p.cancelled() {
        return (0, 0);
    }
    let Ok(md) = fs::symlink_metadata(path) else {
        return (0, 0);
    };
    if !md.is_dir() {
        return (1, md.len());
    }
    let Ok(rd) = fs::read_dir(path) else {
        return (0, 0);
    };
    rd.flatten()
        .map(|d| tree_size(&d.path(), p))
        .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}

pub fn dir_stats(p: &Path, stop: &AtomicBool) -> (u64, u64, u64) {
    let mut files = 0;
    let mut dirs = 0;
    let mut bytes = 0;
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            if md.is_dir() {
                dirs += 1;
                stack.push(e.path());
            } else {
                files += 1;
                bytes += md.len();
            }
        }
    }
    (files, dirs, bytes)
}

fn copy_file(src: &Path, dst: &Path, p: &Progress) -> std::io::Result<()> {
    use std::io::{Read, Write};
    let mut from = fs::File::open(src)?;
    let md = from.metadata()?;
    let mut to = fs::File::create(dst)?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if p.cancelled() {
            drop(to);
            let _ = fs::remove_file(dst);
            return Err(std::io::Error::other("Cancelled"));
        }
        let n = from.read(&mut buf)?;
        if n == 0 {
            break;
        }
        to.write_all(&buf[..n])?;
        p.done.fetch_add(n as u64, Ordering::Relaxed);
        p.written.fetch_add(n as u64, Ordering::Relaxed);
    }
    let _ = to.set_permissions(md.permissions());
    if let Ok(m) = md.modified() {
        let _ = to.set_modified(m);
    }
    Ok(())
}

fn copy_tree(src: &Path, dst: &Path, p: &Progress) -> std::io::Result<()> {
    if p.cancelled() {
        return Err(std::io::Error::other("Cancelled"));
    }
    let md = fs::symlink_metadata(src)?;
    if !md.is_dir() {
        *p.current.lock().unwrap() = src.to_path_buf();
    }
    if md.file_type().is_symlink() {
        let target = fs::read_link(src)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, dst)?;
        #[cfg(windows)]
        {
            if fs::metadata(src).map(|m| m.is_dir()).unwrap_or(false) {
                std::os::windows::fs::symlink_dir(target, dst)?;
            } else {
                std::os::windows::fs::symlink_file(target, dst)?;
            }
        }
        p.advance((1, md.len()));
        return Ok(());
    }
    if md.is_dir() {
        fs::create_dir(dst)?;
        for e in fs::read_dir(src)? {
            let e = e?;
            copy_tree(&e.path(), &dst.join(e.file_name()), p)?;
        }
        Ok(())
    } else {
        copy_file(src, dst, p)?;
        p.advance((1, 0));
        Ok(())
    }
}

pub fn transfer(
    srcs: &[PathBuf],
    dest: &Path,
    cut: bool,
    policy: Conflict,
    p: &Progress,
) -> Result<Vec<Moved>, String> {
    let sizes: Vec<(usize, u64)> = srcs.iter().map(|s| tree_size(s, p)).collect();
    p.files_total
        .store(sizes.iter().map(|s| s.0).sum(), Ordering::Relaxed);
    p.total
        .store(sizes.iter().map(|s| s.1).sum(), Ordering::Relaxed);
    p.counted.store(true, Ordering::Relaxed);
    let mut out = Vec::new();
    for (src, &size) in srcs.iter().zip(&sizes) {
        if p.cancelled() {
            return Err("Cancelled".into());
        }
        let name = file_name(src);
        *p.current.lock().unwrap() = src.clone();
        if cut && src.parent() == Some(dest) {
            p.advance(size);
            continue;
        }
        guard_into_self(src, dest)?;
        let mut target = dest.join(&name);
        let exists = fs::symlink_metadata(&target).is_ok();
        if exists {
            if src.parent() == Some(dest) {
                target = unique_name(dest, &name);
            } else {
                match policy {
                    Conflict::Skip => {
                        p.advance(size);
                        continue;
                    }
                    Conflict::KeepBoth => target = unique_name(dest, &name),
                    Conflict::Replace => {
                        remove(&target).map_err(|e| format!("{name}: {e}"))?;
                    }
                }
            }
        }
        if cut && fs::rename(src, &target).is_ok() {
            p.advance(size);
        } else {
            copy_tree(src, &target, p).map_err(|e| {
                let _ = remove(&target);
                if e.to_string() == "Cancelled" {
                    "Cancelled".to_string()
                } else {
                    format!("{name}: {e}")
                }
            })?;
            if cut {
                remove(src).map_err(|e| format!("{name}: {e}"))?;
            }
        }
        p.items.fetch_add(1, Ordering::Relaxed);
        out.push(Moved {
            from: src.clone(),
            to: target,
        });
    }
    Ok(out)
}

pub fn move_back(from: &Path, to: &Path) -> Result<(), String> {
    if fs::symlink_metadata(to).is_ok() {
        return Err(format!("{} already exists", to.display()));
    }
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let p = Progress::default();
    copy_tree(from, to, &p).map_err(|e| e.to_string())?;
    remove(from).map_err(|e| e.to_string())
}

#[cfg(unix)]
pub fn mode_string(md: &fs::Metadata) -> String {
    use std::os::unix::fs::PermissionsExt;
    let m = md.permissions().mode();
    let bit = |b: u32, c: char| if m & b != 0 { c } else { '-' };
    [
        bit(0o400, 'r'),
        bit(0o200, 'w'),
        bit(0o100, 'x'),
        bit(0o040, 'r'),
        bit(0o020, 'w'),
        bit(0o010, 'x'),
        bit(0o004, 'r'),
        bit(0o002, 'w'),
        bit(0o001, 'x'),
    ]
    .iter()
    .collect::<String>()
        + &format!("  ({:o})", m & 0o777)
}

#[cfg(windows)]
pub fn mode_string(md: &fs::Metadata) -> String {
    if md.permissions().readonly() {
        "Read-only".into()
    } else {
        "Read and write".into()
    }
}

pub const TRASH: &str = "\u{1}trash";

pub fn trash_path() -> PathBuf {
    PathBuf::from(TRASH)
}

pub fn is_trash(p: &Path) -> bool {
    p.as_os_str() == TRASH
}

#[cfg(windows)]
fn trash_mtime() -> Option<SystemTime> {
    None
}

#[cfg(windows)]
pub fn list_trash() -> Result<Vec<Entry>, String> {
    use std::collections::HashMap;
    let items = trash::os_limited::list().map_err(|e| e.to_string())?;
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::with_capacity(items.len());
    for it in items {
        let base = it.name.to_string_lossy().into_owned();
        let n = seen.entry(base.clone()).or_insert(0);
        *n += 1;
        let name = if *n == 1 {
            base.clone()
        } else {
            format!("{base} ({n})")
        };
        let (is_dir, size) = match trash::os_limited::metadata(&it).map(|m| m.size) {
            Ok(trash::TrashItemSize::Entries(_)) => (true, 0),
            Ok(trash::TrashItemSize::Bytes(b)) => (false, b),
            Err(_) => (false, 0),
        };
        let modified = (it.time_deleted >= 0).then(|| {
            SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(it.time_deleted as u64)
        });
        out.push(Entry {
            lower: name.to_lowercase(),
            kind: kind_of(&base, is_dir),
            name,
            path: it.original_path(),
            is_dir,
            is_link: false,
            size,
            modified,
            hidden: false,
            trash_id: Some(it.id.clone()),
        });
    }
    Ok(out)
}

#[cfg(target_os = "macos")]
pub fn list_trash() -> Result<Vec<Entry>, String> {
    Err("Browsing the Trash isn't supported here".into())
}

#[cfg(windows)]
fn trash_items(ids: &[std::ffi::OsString]) -> Result<Vec<trash::TrashItem>, String> {
    let all = trash::os_limited::list().map_err(|e| e.to_string())?;
    Ok(all.into_iter().filter(|i| ids.contains(&i.id)).collect())
}

#[cfg(windows)]
pub fn restore(ids: &[std::ffi::OsString]) -> Result<usize, String> {
    let items = trash_items(ids)?;
    let n = items.len();
    trash::os_limited::restore_all(items).map_err(|e| match e {
        trash::Error::RestoreCollision { path, .. } => format!("{} already exists", path.display()),
        e => e.to_string(),
    })?;
    Ok(n)
}

#[cfg(windows)]
pub fn purge(ids: Option<&[std::ffi::OsString]>) -> Result<usize, String> {
    let items = match ids {
        Some(ids) => trash_items(ids)?,
        None => trash::os_limited::list().map_err(|e| e.to_string())?,
    };
    let n = items.len();
    trash::os_limited::purge_all(items).map_err(|e| e.to_string())?;
    Ok(n)
}

#[cfg(target_os = "macos")]
pub fn restore(_: &[std::ffi::OsString]) -> Result<usize, String> {
    Err("Not supported here".into())
}

#[cfg(target_os = "macos")]
pub fn purge(_: Option<&[std::ffi::OsString]>) -> Result<usize, String> {
    Err("Not supported here".into())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn trash_mtime() -> Option<SystemTime> {
    crate::xdgtrash::mtime()
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn list_trash() -> Result<Vec<Entry>, String> {
    crate::xdgtrash::list()
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn restore(ids: &[std::ffi::OsString]) -> Result<usize, String> {
    crate::xdgtrash::restore(ids)
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn purge(ids: Option<&[std::ffi::OsString]>) -> Result<usize, String> {
    crate::xdgtrash::purge(ids)
}

#[cfg(target_os = "macos")]
fn trash_mtime() -> Option<SystemTime> {
    None
}

#[cfg(unix)]
pub fn same_device(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::symlink_metadata(a), fs::metadata(b)) {
        (Ok(x), Ok(y)) => x.dev() == y.dev(),
        _ => false,
    }
}

#[cfg(windows)]
pub fn same_device(a: &Path, b: &Path) -> bool {
    a.components().next() == b.components().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("quay-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("src/folder/deep")).unwrap();
        fs::create_dir_all(d.join("dest")).unwrap();
        fs::write(d.join("src/folder/a"), [1; 100]).unwrap();
        fs::write(d.join("src/folder/deep/b"), [2; 200]).unwrap();
        fs::write(d.join("src/c"), [3; 50]).unwrap();
        d
    }

    fn counts(p: &Progress) -> [u64; 5] {
        [
            p.files.load(Ordering::Relaxed) as u64,
            p.files_total.load(Ordering::Relaxed) as u64,
            p.done.load(Ordering::Relaxed),
            p.total.load(Ordering::Relaxed),
            p.written.load(Ordering::Relaxed),
        ]
    }

    #[test]
    fn copy_counts_every_file_and_byte() {
        let d = sandbox("copy");
        let p = Progress::default();
        let srcs = [d.join("src/folder"), d.join("src/c")];
        let out = transfer(&srcs, &d.join("dest"), false, Conflict::KeepBoth, &p).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(counts(&p), [3, 3, 350, 350, 350]);
        assert_eq!(*p.current.lock().unwrap(), d.join("src/c"));
        assert_eq!(
            fs::read(d.join("dest/folder/deep/b")).unwrap(),
            vec![2; 200]
        );
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn skipped_and_renamed_files_are_done_but_not_written() {
        let d = sandbox("skip");
        fs::write(d.join("dest/c"), []).unwrap();
        let p = Progress::default();
        let srcs = [d.join("src/folder"), d.join("src/c")];
        let out = transfer(&srcs, &d.join("dest"), true, Conflict::Skip, &p).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(counts(&p), [3, 3, 350, 350, 0]);
        assert!(d.join("src/c").exists() && !d.join("src/folder").exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn cancelled_before_counting_copies_nothing() {
        let d = sandbox("cancel");
        let p = Progress::default();
        p.cancel.store(true, Ordering::Relaxed);
        let r = transfer(
            &[d.join("src/folder")],
            &d.join("dest"),
            false,
            Conflict::KeepBoth,
            &p,
        );
        assert!(r.is_err_and(|e| e == "Cancelled"));
        assert!(!d.join("dest/folder").exists());
        fs::remove_dir_all(d).unwrap();
    }
}
