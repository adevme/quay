use std::path::PathBuf;

pub struct Config {
    pub scale: f32,
    pub zoom: f32,
    pub grid: bool,
    pub hidden: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            scale: 1.0,
            zoom: 1.0,
            grid: false,
            hidden: false,
        }
    }
}

pub fn path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("quay").join("config"))
}

pub fn load() -> Config {
    let mut c = Config::default();
    let Some(text) = path().and_then(|p| std::fs::read_to_string(p).ok()) else {
        return c;
    };

    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().trim_matches('"'));
        match k.as_str() {
            "scale" => {
                if let Ok(x) = v.parse::<f32>() {
                    c.scale = x.clamp(0.5, 3.0);
                }
            }
            "zoom" => {
                if let Ok(x) = v.parse::<f32>() {
                    c.zoom = x.clamp(0.75, 3.0);
                }
            }
            "view" => c.grid = v.eq_ignore_ascii_case("grid"),
            "hidden" => c.hidden = matches!(v, "true" | "yes" | "1"),
            _ => {}
        }
    }
    c
}
