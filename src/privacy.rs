use image::{RgbaImage, imageops};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Off,
    Blur,
    Thermal,
}

const RAMP_R: [f32; 8] = [0.04, 0.20, 0.42, 0.68, 0.88, 1.0, 1.0, 1.0];
const RAMP_G: [f32; 8] = [0.02, 0.03, 0.04, 0.07, 0.20, 0.45, 0.72, 0.95];
const RAMP_B: [f32; 8] = [0.16, 0.38, 0.50, 0.40, 0.18, 0.05, 0.12, 0.58];

#[cfg(unix)]
fn flag_path() -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let dir = match std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => {
            let uid = std::fs::metadata("/proc/self").ok()?.uid();
            PathBuf::from(format!("/run/user/{uid}"))
        }
    };
    Some(dir.join("adev-thermal"))
}

#[cfg(not(unix))]
fn flag_path() -> Option<PathBuf> {
    None
}

fn look_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("adev").join("privacy-look"))
}

pub fn current() -> Look {
    let Some(flag) = flag_path() else {
        return Look::Off;
    };
    if !flag.exists() {
        return Look::Off;
    }
    let letter = look_path()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| b.into_iter().find(|c| !c.is_ascii_whitespace()))
        .map(|c| c.to_ascii_uppercase());
    match letter {
        Some(b'A') | Some(b'C') | Some(b'D') => Look::Blur,
        _ => Look::Thermal,
    }
}

pub fn apply(img: RgbaImage, look: Look) -> RgbaImage {
    let h = img.height().max(1) as f32;
    match look {
        Look::Off => img,
        Look::Blur => imageops::fast_blur(&img, (0.03 * h).max(1.0)),
        Look::Thermal => {
            let mut gray = img;
            for p in gray.pixels_mut() {
                let y = (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                p[0] = y;
                p[1] = y;
                p[2] = y;
            }
            let mut out = imageops::fast_blur(&gray, (0.012 * h).max(1.0));
            for p in out.pixels_mut() {
                let k = ((p[0] as usize * 8) / 256).min(7);
                p[0] = (RAMP_R[k] * 255.0).round() as u8;
                p[1] = (RAMP_G[k] * 255.0).round() as u8;
                p[2] = (RAMP_B[k] * 255.0).round() as u8;
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn sample() -> RgbaImage {
        RgbaImage::from_fn(64, 48, |x, y| {
            if (x / 8 + y / 8) % 2 == 0 {
                Rgba([250, 250, 250, 255])
            } else {
                Rgba([5, 5, 5, 255])
            }
        })
    }

    #[test]
    fn off_keeps_pixels() {
        let s = sample();
        assert_eq!(apply(s.clone(), Look::Off), s);
    }

    #[test]
    fn blur_smooths_edges() {
        let out = apply(sample(), Look::Blur);
        let p = out.get_pixel(8, 4);
        assert!(p[0] > 40 && p[0] < 215);
        assert_eq!(out.dimensions(), (64, 48));
    }

    #[test]
    fn thermal_uses_ramp_colours() {
        let out = apply(sample(), Look::Thermal);
        for p in out.pixels() {
            let k = (0..8).find(|&k| {
                p[0] == (RAMP_R[k] * 255.0).round() as u8
                    && p[1] == (RAMP_G[k] * 255.0).round() as u8
                    && p[2] == (RAMP_B[k] * 255.0).round() as u8
            });
            assert!(k.is_some());
        }
    }
}
