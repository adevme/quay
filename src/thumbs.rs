use crate::fsops::{Entry, Kind};
use crate::privacy::{self, Look};
use iced::widget::image::Handle;
use md5::{Digest, Md5};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use std::time::SystemTime;
use tokio::sync::Semaphore;

static SLOTS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(4));
const MAX_IMAGE_BYTES: u64 = 80 << 20;
const SIZE: u32 = 384;

fn ext(e: &Entry) -> &str {
    e.lower.rsplit_once('.').map(|(_, x)| x).unwrap_or("")
}

pub fn supported(e: &Entry) -> bool {
    match e.kind {
        Kind::Image => {
            e.size <= MAX_IMAGE_BYTES
                && matches!(ext(e), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp")
        }
        Kind::Video => e.size > 0,
        _ => false,
    }
}

pub async fn make(e: Entry, look: Look) -> Option<Handle> {
    let _slot = SLOTS.acquire().await.ok()?;
    tokio::task::spawn_blocking(move || build(&e).map(|t| handle(t, look)))
        .await
        .ok()
        .flatten()
}

fn handle(t: image::RgbaImage, look: Look) -> Handle {
    let t = privacy::apply(t, look);
    let (w, h) = (t.width(), t.height());
    Handle::from_rgba(w, h, t.into_raw())
}

fn build(e: &Entry) -> Option<image::RgbaImage> {
    if let Some(t) = from_shared_cache(e) {
        return Some(t);
    }
    let own = own_cache_path(e);
    if let Some(p) = &own
        && let Some(t) = load_png(p)
    {
        return Some(t);
    }
    let img = match e.kind {
        Kind::Video => video_frame(&e.path, SIZE)?,
        _ => image::ImageReader::open(&e.path)
            .ok()?
            .with_guessed_format()
            .ok()?
            .decode()
            .ok()?,
    };
    let t = img.thumbnail(SIZE, SIZE).to_rgba8();
    if let Some(p) = own {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = t.save_with_format(&p, image::ImageFormat::Png);
    }
    Some(t)
}

fn load_png(p: &Path) -> Option<image::RgbaImage> {
    let img = image::open(p).ok()?;
    let img = if img.width() > SIZE || img.height() > SIZE {
        img.thumbnail(SIZE, SIZE)
    } else {
        img
    }
    .to_rgba8();
    Some(img)
}

fn md5_hex(s: &[u8]) -> String {
    let d = Md5::digest(s);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn file_uri(p: &Path) -> Option<String> {
    let s = p.to_str()?;
    let mut out = String::from("file://");
    for b in s.bytes() {
        let keep = b.is_ascii_alphanumeric() || b"-_.~!$&'()*+,;=:@/".contains(&b);
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Some(out)
}

fn from_shared_cache(e: &Entry) -> Option<image::RgbaImage> {
    if cfg!(windows) {
        return None;
    }
    let base = dirs::cache_dir()?.join("thumbnails");
    let name = format!("{}.png", md5_hex(file_uri(&e.path)?.as_bytes()));
    for size in ["x-large", "xx-large", "large", "normal"] {
        let p = base.join(size).join(&name);
        if let Ok(md) = std::fs::metadata(&p)
            && fresh(md.modified().ok(), e.modified)
            && let Some(h) = load_png(&p)
        {
            return Some(h);
        }
    }
    None
}

fn fresh(thumb: Option<SystemTime>, file: Option<SystemTime>) -> bool {
    match (thumb, file) {
        (Some(t), Some(f)) => t >= f,
        _ => false,
    }
}

fn own_cache_path(e: &Entry) -> Option<PathBuf> {
    let secs = e
        .modified
        .and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let key = format!("{}|{}|{}|{SIZE}", e.path.display(), secs, e.size);
    Some(
        dirs::cache_dir()?
            .join("quay")
            .join("thumbs")
            .join(format!("{}.png", md5_hex(key.as_bytes()))),
    )
}

fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
}

fn video_frame(path: &Path, size: u32) -> Option<image::DynamicImage> {
    let tmp = std::env::temp_dir().join(format!(
        "quay-{}-{size}-{}.png",
        std::process::id(),
        md5_hex(path.as_os_str().as_encoded_bytes())
    ));
    let ok = quiet(
        Command::new("ffmpegthumbnailer")
            .arg("-i")
            .arg(path)
            .arg("-o")
            .arg(&tmp)
            .args(["-s", &size.to_string(), "-t", "10%", "-c", "png"]),
    )
    .status()
    .map(|s| s.success())
    .unwrap_or(false);
    if !ok || !tmp.exists() {
        for at in ["5", "0"] {
            let done = quiet(
                Command::new("ffmpeg")
                    .args(["-nostdin", "-y", "-loglevel", "error", "-ss", at, "-i"])
                    .arg(path)
                    .args([
                        "-frames:v",
                        "1",
                        "-vf",
                        &format!("scale={size}:-2"),
                        "-threads",
                        "1",
                    ])
                    .arg(&tmp),
            )
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
            if done && tmp.exists() {
                break;
            }
        }
    }
    let img = image::open(&tmp).ok();
    let _ = std::fs::remove_file(&tmp);
    img
}

pub fn big(e: &Entry, look: Look) -> Option<Handle> {
    let img = match e.kind {
        Kind::Video => video_frame(&e.path, 1280)?,
        _ => image::ImageReader::open(&e.path)
            .ok()?
            .with_guessed_format()
            .ok()?
            .decode()
            .ok()?,
    };
    let img = if img.width() > 2400 || img.height() > 1600 {
        img.resize(2400, 1600, image::imageops::FilterType::Triangle)
    } else {
        img
    }
    .to_rgba8();
    Some(handle(img, look))
}
