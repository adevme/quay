use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceIcon {
    Home,
    Desktop,
    Documents,
    Downloads,
    Music,
    Pictures,
    Videos,
    Drive,
    Bookmark,
    Trash,
}

#[derive(Debug, Clone)]
pub struct Place {
    pub name: String,
    pub path: PathBuf,
    pub icon: PlaceIcon,
}

pub fn standard() -> Vec<Place> {
    let mut v = Vec::new();
    let mut add = |p: Option<PathBuf>, name: &str, icon| {
        if let Some(p) = p
            && p.is_dir()
            && !v.iter().any(|x: &Place| x.path == p)
        {
            v.push(Place {
                name: name.into(),
                path: p,
                icon,
            });
        }
    };
    add(dirs::home_dir(), "Home", PlaceIcon::Home);
    add(dirs::desktop_dir(), "Desktop", PlaceIcon::Desktop);
    add(dirs::document_dir(), "Documents", PlaceIcon::Documents);
    add(dirs::download_dir(), "Downloads", PlaceIcon::Downloads);
    add(dirs::audio_dir(), "Music", PlaceIcon::Music);
    add(dirs::picture_dir(), "Pictures", PlaceIcon::Pictures);
    add(dirs::video_dir(), "Videos", PlaceIcon::Videos);
    v
}

#[cfg(not(windows))]
pub fn devices() -> Vec<Place> {
    let mut v = vec![Place {
        name: "File System".into(),
        path: "/".into(),
        icon: PlaceIcon::Drive,
    }];
    let Ok(mounts) = std::fs::read_to_string("/proc/mounts") else {
        return v;
    };
    for line in mounts.lines() {
        let mut it = line.split_whitespace();
        let (Some(dev), Some(mp), Some(fstype)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        let mp = unescape_mount(mp);
        let interesting = mp.starts_with("/mnt/")
            || mp.starts_with("/media/")
            || mp.starts_with("/run/media/")
            || (mp == "/home" && dev.starts_with("/dev/"));
        let pseudo = matches!(fstype, "autofs" | "tmpfs" | "proc" | "sysfs" | "devtmpfs");
        if !interesting || pseudo || v.iter().any(|p| p.path == Path::new(&mp)) {
            continue;
        }
        let name = Path::new(&mp)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| mp.clone());
        v.push(Place {
            name,
            path: mp.into(),
            icon: PlaceIcon::Drive,
        });
    }
    v
}

#[cfg(not(windows))]
fn unescape_mount(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() {
            if let Ok(n) =
                u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 4]).unwrap_or("x"), 8)
            {
                out.push(n);
                i += 4;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(windows)]
pub fn devices() -> Vec<Place> {
    let mask = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
    (0..26)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| {
            let letter = (b'A' + i as u8) as char;
            Place {
                name: format!("{letter}:"),
                path: format!("{letter}:\\").into(),
                icon: PlaceIcon::Drive,
            }
        })
        .collect()
}

fn bookmarks_file() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("quay").join("bookmarks"))
}

pub fn load_bookmarks() -> Vec<PathBuf> {
    bookmarks_file()
        .and_then(|f| read_bookmarks(&f).ok())
        .unwrap_or_default()
}

pub fn change_bookmarks(change: impl FnOnce(&mut Vec<PathBuf>)) -> Result<Vec<PathBuf>, String> {
    let f = bookmarks_file().ok_or("No config folder")?;
    change_file(&f, change).map_err(|e| format!("Bookmarks not saved: {e}"))
}

fn read_bookmarks(f: &Path) -> std::io::Result<Vec<PathBuf>> {
    let s = match std::fs::read_to_string(f) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        r => r?,
    };
    Ok(s.lines()
        .filter(|l| !l.trim().is_empty())
        .map(PathBuf::from)
        .collect())
}

fn change_file(f: &Path, change: impl FnOnce(&mut Vec<PathBuf>)) -> std::io::Result<Vec<PathBuf>> {
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut list = read_bookmarks(f)?;
    change(&mut list);
    let body: String = list.iter().map(|p| format!("{}\n", p.display())).collect();
    let real = std::fs::canonicalize(f).unwrap_or_else(|_| f.to_path_buf());
    let tmp = real.with_extension(format!("new-{}", std::process::id()));
    std::fs::write(&tmp, body)
        .and_then(|_| std::fs::rename(&tmp, &real))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })?;
    Ok(list)
}

#[cfg(test)]
mod bookmark_tests;

#[cfg(not(windows))]
pub fn gtk_bookmarks() -> Vec<PathBuf> {
    let Some(cfg) = dirs::config_dir() else {
        return vec![];
    };
    let Ok(s) = std::fs::read_to_string(cfg.join("gtk-3.0").join("bookmarks")) else {
        return vec![];
    };
    s.lines()
        .filter_map(|l| l.split_whitespace().next())
        .filter_map(|u| u.strip_prefix("file://"))
        .map(|p| PathBuf::from(percent_decode(p)))
        .collect()
}

#[cfg(windows)]
pub fn gtk_bookmarks() -> Vec<PathBuf> {
    vec![]
}

#[cfg(not(windows))]
fn percent_decode(s: &str) -> String {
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
