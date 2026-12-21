use crate::fsops::{Entry, Kind};
use crate::privacy::{self, Look};
use iced::widget::image::Handle;
use md5::{Digest, Md5};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{Semaphore, watch};

static SLOTS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(4));
const MAX_IMAGE_BYTES: u64 = 80 << 20;
const SIZE: u32 = 384;
const TOOL_LIMIT: Duration = Duration::from_secs(20);
const CACHE_IMAGES_OVER: u64 = 1 << 20;
const PREVIEW_CACHE_MAX: u64 = 512 << 20;
const PREVIEW_CACHE_KEEP: u64 = 384 << 20;
static PREVIEWS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(3));
static HOLD: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::Sender::new(false));
static SEQ: AtomicU64 = AtomicU64::new(0);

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

pub fn hold(on: bool) {
    HOLD.send_if_modified(|h| std::mem::replace(h, on) != on);
}

pub async fn make(e: Entry, look: Look) -> Option<Handle> {
    let mut held = HOLD.subscribe();
    let _slot = loop {
        held.wait_for(|h| !*h).await.ok()?;
        let slot = SLOTS.acquire().await.ok()?;
        if !*held.borrow() {
            break slot;
        }
    };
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
        Kind::Video => video_frame(&e.path, SIZE, &AtomicBool::new(false))?,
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

pub fn key(e: &Entry) -> String {
    let nanos = e
        .modified
        .and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    md5_hex(format!("{}|{nanos}|{}", e.path.display(), e.size).as_bytes())
}

fn preview_dir() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("quay").join("previews"))
}

pub fn cached(e: &Entry, look: Look) -> Option<Handle> {
    from_shared_cache(e)
        .or_else(|| load_png(&own_cache_path(e)?))
        .map(|t| handle(t, look))
}

pub fn trim_previews() {
    let Some(list) = preview_dir().and_then(|d| std::fs::read_dir(d).ok()) else {
        return;
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = list
        .flatten()
        .filter_map(|f| {
            let md = f.metadata().ok()?;
            Some((md.modified().ok()?, md.len(), f.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= PREVIEW_CACHE_MAX {
        return;
    }
    files.sort();
    for (_, len, path) in files {
        if total <= PREVIEW_CACHE_KEEP {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= len;
        }
    }
}

fn run_until(cmd: &mut Command, end: Instant, cancel: &AtomicBool) -> bool {
    let Ok(mut child) = quiet(cmd).spawn() else {
        return false;
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < end && !cancel.load(Ordering::Relaxed) => {
                std::thread::sleep(Duration::from_millis(5));
            }
            _ => break,
        }
    }
    let _ = child.kill();
    std::thread::spawn(move || child.wait());
    false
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

fn video_frame(path: &Path, size: u32, cancel: &AtomicBool) -> Option<image::DynamicImage> {
    let tmp = std::env::temp_dir().join(format!(
        "quay-{}-{}-{size}.png",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let end = Instant::now() + TOOL_LIMIT;
    let ok = run_until(
        Command::new("ffmpegthumbnailer")
            .arg("-i")
            .arg(path)
            .arg("-o")
            .arg(&tmp)
            .args(["-s", &size.to_string(), "-t", "10%", "-c", "png"]),
        end,
        cancel,
    );
    if !ok || !tmp.exists() {
        for at in ["5", "0"] {
            if Instant::now() >= end || cancel.load(Ordering::Relaxed) {
                break;
            }
            let done = run_until(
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
                end,
                cancel,
            );
            if done && tmp.exists() {
                break;
            }
        }
    }
    let img = image::open(&tmp).ok();
    let _ = std::fs::remove_file(&tmp);
    img
}

pub async fn preview(e: Entry, look: Look, cancel: Arc<AtomicBool>) -> Option<Handle> {
    let _slot = PREVIEWS.acquire().await.ok()?;
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    tokio::task::spawn_blocking(move || big(&e, &cancel).map(|t| handle(t, look)))
        .await
        .ok()
        .flatten()
}

fn read_image(p: &Path) -> Option<image::DynamicImage> {
    image::ImageReader::open(p)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()
}

fn big(e: &Entry, cancel: &AtomicBool) -> Option<image::RgbaImage> {
    let own = preview_dir().map(|d| d.join(key(e)));
    if let Some(img) = own.as_deref().and_then(read_image) {
        return Some(img.into_rgba8());
    }
    let img = match e.kind {
        Kind::Video => video_frame(&e.path, 1280, cancel)?,
        _ => read_image(&e.path)?,
    };
    let img = if img.width() > 2400 || img.height() > 1600 {
        img.resize(2400, 1600, image::imageops::FilterType::Triangle)
    } else {
        img
    }
    .into_rgba8();
    if (e.kind == Kind::Video || e.size > CACHE_IMAGES_OVER)
        && let Some(p) = own
    {
        store(&p, &img);
    }
    Some(img)
}

fn store(p: &Path, img: &image::RgbaImage) {
    let Some(dir) = p.parent() else {
        return;
    };
    let _ = std::fs::create_dir_all(dir);
    let tmp = p.with_extension(SEQ.fetch_add(1, Ordering::Relaxed).to_string());
    let written = std::fs::File::create(&tmp).ok().and_then(|f| {
        let mut out = std::io::BufWriter::new(f);
        if img.pixels().all(|px| px[3] == 255) {
            let rgb = image::DynamicImage::ImageRgba8(img.clone()).into_rgb8();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92)
                .encode_image(&rgb)
                .ok()?;
        } else {
            img.write_to(&mut out, image::ImageFormat::Png).ok()?;
        }
        std::io::Write::flush(&mut out).ok()
    });
    if written.is_none() || std::fs::rename(&tmp, p).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}
