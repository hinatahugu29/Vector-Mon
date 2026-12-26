//! 設定と自動保存（`%APPDATA%\Vector-Mon\`）。Grid-Mon と同じく、破損ファイルは退避してから既定値で起動する。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use vmon_core::Recipe;

pub fn config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Vector-Mon"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(|d| PathBuf::from(d).join("Library/Application Support/Vector-Mon"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|d| PathBuf::from(d).join(".config")))
            .map(|d| d.join("vector-mon"))
    }
}

fn backup_corrupt(path: &std::path::Path) {
    let bak = path.with_extension("json.corrupt.bak");
    let _ = std::fs::rename(path, bak);
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub last_path: Option<PathBuf>,
    pub snap: f64,
    pub dark_canvas: bool,
    pub show_grid: bool,
    pub show_construction: bool,
    /// 合成後の輪郭（輪郭 SVG で書き出される形）をキャンバスに重ねる
    pub show_outline: bool,
    pub auto_solve: bool,
    pub png_size: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            last_path: None,
            snap: 0.5,
            dark_canvas: false,
            show_grid: true,
            show_construction: true,
            show_outline: false,
            auto_solve: true,
            png_size: 512,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let Some(path) = config_dir().map(|d| d.join("settings.json")) else {
            return Self::default();
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|_| {
            backup_corrupt(&path);
            Self::default()
        })
    }
    pub fn save(&self) {
        if let Some(path) = config_dir().map(|d| d.join("settings.json"))
            && let Ok(json) = serde_json::to_string_pretty(self)
        {
            let _ = vmon_core::write_atomic(&path, json.as_bytes());
        }
    }
}

pub fn load_autosave() -> Option<Recipe> {
    let path = config_dir()?.join("autosave.json");
    let text = std::fs::read_to_string(&path).ok()?;
    match Recipe::from_json_str(&text) {
        Ok(r) => Some(r),
        Err(_) => {
            backup_corrupt(&path);
            None
        }
    }
}

pub fn save_autosave(recipe: &Recipe) {
    if let Some(path) = config_dir().map(|d| d.join("autosave.json")) {
        let _ = vmon_core::write_atomic(&path, recipe.to_json_pretty().as_bytes());
    }
}
