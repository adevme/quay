use std::fs;
use std::path::PathBuf;

#[cfg(all(unix, not(target_os = "macos")))]
const DESKTOP: &str = include_str!("../assets/quay.desktop");
#[cfg(all(unix, not(target_os = "macos")))]
const SVG: &[u8] = include_bytes!("../assets/quay.svg");
#[cfg(all(unix, not(target_os = "macos")))]
const PNGS: [(u32, &[u8]); 8] = [
    (16, include_bytes!("../assets/icons/16.png")),
    (24, include_bytes!("../assets/icons/24.png")),
    (32, include_bytes!("../assets/icons/32.png")),
    (48, include_bytes!("../assets/icons/48.png")),
    (64, include_bytes!("../assets/icons/64.png")),
    (128, include_bytes!("../assets/icons/128.png")),
    (256, include_bytes!("../assets/icons/256.png")),
    (512, include_bytes!("../assets/icons/512.png")),
];

fn write(p: &PathBuf, data: &[u8]) -> Result<(), String> {
    if let Some(d) = p.parent() {
        fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    fs::write(p, data).map_err(|e| format!("{}: {e}", p.display()))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn targets() -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let home = dirs::home_dir().ok_or("No home folder")?;
    let data = dirs::data_dir().ok_or("No data folder")?;
    Ok((
        home.join(".local/bin/quay"),
        data.join("applications/quay.desktop"),
        data.join("icons/hicolor"),
    ))
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn install() -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;
    let (bin, desktop, icons) = targets()?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    if me != bin {
        if let Some(d) = bin.parent() {
            fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let tmp = bin.with_extension("new");
        fs::copy(&me, &tmp).map_err(|e| format!("{}: {e}", bin.display()))?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &bin).map_err(|e| e.to_string())?;
    }
    let exec_line = format!("Exec={} %U", bin.display());
    let body: String = DESKTOP
        .lines()
        .map(|l| {
            if l.starts_with("Exec=") {
                exec_line.clone()
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    write(&desktop, body.as_bytes())?;
    for (s, data) in PNGS {
        write(
            &icons.join(format!("{s}x{s}/apps/quay.png")),
            data,
        )?;
    }
    write(&icons.join("scalable/apps/quay.svg"), SVG)?;
    let _ = std::process::Command::new("update-desktop-database")
        .arg(desktop.parent().unwrap())
        .status();
    let _ = std::process::Command::new("gtk-update-icon-cache")
        .args(["-q", "-t", "-f"])
        .arg(&icons)
        .status();
    Ok(format!(
        "Installed:\n  {}\n  {}\n  icons in {}\nMake it the default file manager with:\n  xdg-mime default quay.desktop inode/directory",
        bin.display(),
        desktop.display(),
        icons.display()
    ))
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn uninstall() -> Result<String, String> {
    let (bin, desktop, icons) = targets()?;
    let mut gone = Vec::new();
    for p in [bin, desktop] {
        if fs::remove_file(&p).is_ok() {
            gone.push(p.display().to_string());
        }
    }
    for (s, _) in PNGS {
        let _ = fs::remove_file(icons.join(format!("{s}x{s}/apps/quay.png")));
    }
    let _ = fs::remove_file(icons.join("scalable/apps/quay.svg"));
    Ok(format!("Removed:\n  {}", gone.join("\n  ")))
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

#[cfg(windows)]
fn dirs_win() -> Result<(PathBuf, PathBuf), String> {
    let local = dirs::data_local_dir().ok_or("No LocalAppData")?;
    let roaming = dirs::data_dir().ok_or("No AppData")?;
    Ok((
        local
            .join("Programs")
            .join("quay")
            .join("quay.exe"),
        roaming.join("Microsoft\\Windows\\Start Menu\\Programs\\Quay.lnk"),
    ))
}

#[cfg(windows)]
fn shortcut(target: &std::path::Path, link: &std::path::Path) -> Result<(), String> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    use windows::core::{HSTRING, Interface};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let sl: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        sl.SetPath(&HSTRING::from(target.as_os_str()))
            .map_err(|e| e.to_string())?;
        sl.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)
            .map_err(|e| e.to_string())?;
        if let Some(d) = target.parent() {
            sl.SetWorkingDirectory(&HSTRING::from(d.as_os_str()))
                .map_err(|e| e.to_string())?;
        }
        let pf: IPersistFile = sl.cast().map_err(|e| e.to_string())?;
        pf.Save(&HSTRING::from(link.as_os_str()), true)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(windows)]
const UNINSTALL_KEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\quay";

#[cfg(windows)]
fn register(exe: &std::path::Path) -> Result<(), String> {
    use windows::Win32::System::Registry::*;
    use windows::core::PCWSTR;
    unsafe {
        let mut key = HKEY::default();
        let k = wide(UNINSTALL_KEY);
        let r = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        );
        if r.is_err() {
            return Err(format!("Registry: {r:?}"));
        }
        let exe_s = exe.display().to_string();
        let vals = [
            ("DisplayName", "Quay".to_string()),
            ("DisplayIcon", exe_s.clone()),
            ("DisplayVersion", env!("CARGO_PKG_VERSION").to_string()),
            ("Publisher", "adev".to_string()),
            ("UninstallString", format!("\"{exe_s}\" --uninstall")),
            (
                "InstallLocation",
                exe.parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            ),
        ];
        for (name, val) in vals {
            let n = wide(name);
            let v = wide(&val);
            let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
            let _ = RegSetValueExW(key, PCWSTR(n.as_ptr()), None, REG_SZ, Some(bytes));
        }
        let _ = RegCloseKey(key);
    }
    Ok(())
}

#[cfg(windows)]
pub fn install() -> Result<String, String> {
    let (exe, link) = dirs_win()?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    if me != exe {
        write(&exe, &fs::read(&me).map_err(|e| e.to_string())?)?;
    }
    if let Some(d) = link.parent() {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    shortcut(&exe, &link)?;
    register(&exe)?;
    Ok(format!(
        "Installed to {}\nStart Menu: {}",
        exe.display(),
        link.display()
    ))
}

#[cfg(windows)]
pub fn uninstall() -> Result<String, String> {
    use windows::Win32::System::Registry::*;
    use windows::core::PCWSTR;
    let (exe, link) = dirs_win()?;
    let _ = fs::remove_file(&link);
    unsafe {
        let k = wide(UNINSTALL_KEY);
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()));
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    if me == exe {
        let _ = std::process::Command::new("cmd")
            .args([
                "/C",
                "ping",
                "-n",
                "2",
                "127.0.0.1",
                ">NUL",
                "&",
                "rmdir",
                "/S",
                "/Q",
            ])
            .arg(exe.parent().unwrap())
            .spawn();
    } else if let Some(d) = exe.parent() {
        let _ = fs::remove_dir_all(d);
    }
    Ok("Quay was removed".into())
}

#[cfg(target_os = "macos")]
pub fn install() -> Result<String, String> {
    Err("Not supported on this system".into())
}

#[cfg(target_os = "macos")]
pub fn uninstall() -> Result<String, String> {
    Err("Not supported on this system".into())
}
