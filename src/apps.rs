#![cfg_attr(windows, allow(dead_code))]

use std::path::Path;

#[derive(Debug, Clone)]
pub struct DesktopApp {
    pub name: String,
    pub exec: String,
    pub mimes: Vec<String>,
}

#[cfg(not(windows))]
pub fn load() -> Vec<DesktopApp> {
    use std::collections::HashMap;
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();

    if let Some(d) = dirs::data_dir() {
        dirs.push(d.join("applications"));
        dirs.push(d.join("flatpak/exports/share/applications"));
    }
    let data_dirs =
        std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());

    for d in data_dirs.split(':').filter(|d| !d.is_empty()) {
        dirs.push(Path::new(d).join("applications"));
    }
    dirs.push("/var/lib/flatpak/exports/share/applications".into());

    let mut seen: HashMap<String, Option<DesktopApp>> = HashMap::new();

    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };

        for f in rd.flatten() {
            let id = f.file_name().to_string_lossy().into_owned();

            if !id.ends_with(".desktop") || seen.contains_key(&id) {
                continue;
            }
            let parsed = std::fs::read_to_string(f.path())
                .ok()
                .and_then(|s| parse(&s));
            seen.insert(id, parsed);
        }
    }
    let mut v: Vec<DesktopApp> = seen.into_values().flatten().collect();
    v.sort_by_key(|a| a.name.to_lowercase());
    v.dedup_by(|a, b| a.name == b.name && a.exec == b.exec);
    v
}

#[cfg(windows)]
pub fn load() -> Vec<DesktopApp> {
    Vec::new()
}

#[cfg(not(windows))]
fn parse(s: &str) -> Option<DesktopApp> {
    let mut in_entry = false;
    let (mut name, mut exec, mut mimes) = (None, None, Vec::new());
    let mut hidden = false;
    let mut is_app = true;

    for line in s.lines() {
        let line = line.trim();

        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }

        if !in_entry {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "Name" => name = Some(v.trim().to_string()),
            "Exec" => exec = Some(v.trim().to_string()),
            "MimeType" => {
                mimes = v
                    .split(';')
                    .filter(|m| !m.is_empty())
                    .map(str::to_string)
                    .collect()
            }
            "NoDisplay" | "Hidden" => hidden |= v.trim() == "true",
            "Type" => is_app = v.trim() == "Application",
            _ => {}
        }
    }

    if hidden || !is_app {
        return None;
    }
    Some(DesktopApp {
        name: name?,
        exec: exec?,
        mimes,
    })
}

pub fn mime_of(path: &Path) -> String {
    if path.is_dir() {
        return "inode/directory".into();
    }
    mime_guess::from_path(path)
        .first_raw()
        .unwrap_or("application/octet-stream")
        .to_string()
}

pub fn handles(app: &DesktopApp, mime: &str) -> bool {
    let major = mime.split('/').next().unwrap_or("");
    app.mimes
        .iter()
        .any(|m| m == mime || m.strip_suffix("/*") == Some(major))
}

fn split_exec(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    let mut chars = s.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            '\\' if quoted => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            ' ' | '\t' if !quoted => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            _ => cur.push(c),
        }
    }

    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn launch(app: &DesktopApp, path: &Path) -> Result<(), String> {
    let file = path.to_string_lossy().into_owned();
    let mut args: Vec<String> = Vec::new();
    let mut used = false;

    for a in split_exec(&app.exec) {
        match a.as_str() {
            "%f" | "%F" | "%u" | "%U" => {
                args.push(file.clone());
                used = true;
            }
            "%i" | "%c" | "%k" => {}
            _ => {
                let a = a.replace("%%", "\u{0}");
                let a = ["%f", "%F", "%u", "%U"].iter().fold(a, |acc, k| {
                    if acc.contains(k) {
                        used = true;
                    }
                    acc.replace(k, &file)
                });
                let a = a
                    .replace("%c", &app.name)
                    .replace("%k", "")
                    .replace("%i", "");
                args.push(a.replace('\u{0}', "%"));
            }
        }
    }

    if !used {
        args.push(file);
    }
    let Some((prog, rest)) = args.split_first() else {
        return Err("Bad Exec line".into());
    };
    std::process::Command::new(prog)
        .args(rest)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{}: {e}", app.name))
}

#[cfg(windows)]
pub fn system_picker(path: &Path) -> Result<(), String> {
    std::process::Command::new("rundll32.exe")
        .arg("shell32.dll,OpenAs_RunDLL")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}
