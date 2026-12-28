//! 設定と自動保存（`%APPDATA%\Vector-Mon\`）。Grid-Mon と同じく、破損ファイルは退避してから既定値で起動する。

use std::collections::BTreeMap;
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

/// 最近使ったファイルを覚えておく数。
const RECENT_MAX: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 最近使ったファイル（新しい順。レシピ・セット・SVG）
    pub recent: Vec<PathBuf>,
    /// 前の版の設定（最後のファイル 1 つだけ）。読むときに `recent` へ移す
    #[serde(skip_serializing)]
    last_path: Option<PathBuf>,
    pub snap: f64,
    pub dark_canvas: bool,
    pub show_grid: bool,
    pub show_construction: bool,
    /// 合成後の輪郭（輪郭 SVG で書き出される形）をキャンバスに重ねる
    pub show_outline: bool,
    /// アイコンの基準枠（円・正方形・縦長・横長のキーライン）をキャンバスに薄く重ねる。表示だけでレシピには入らない
    pub show_keylines: bool,
    pub auto_solve: bool,
    /// ドラッグ・作図でほかの図形の点（端・角・中心）に吸着する
    pub object_snap: bool,
    /// 点に加えて、線の上（いちばん近い位置）と 2 つの図形の交点にも吸着する（点への吸着がオンのとき）
    pub curve_snap: bool,
    pub png_size: u32,
    /// 「文字をパスにする」で使うフォントファイル（最後に選んだもの）
    pub text_font: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            recent: Vec::new(),
            last_path: None,
            snap: 0.5,
            dark_canvas: false,
            show_grid: true,
            show_construction: true,
            show_outline: false,
            show_keylines: false,
            auto_solve: true,
            object_snap: true,
            curve_snap: true,
            png_size: 512,
            text_font: None,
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
        Self::parse(&text).unwrap_or_else(|_| {
            backup_corrupt(&path);
            Self::default()
        })
    }

    fn parse(text: &str) -> serde_json::Result<Self> {
        let mut s: Self = serde_json::from_str(text)?;
        if let Some(p) = s.last_path.take()
            && s.recent.is_empty()
        {
            s.recent.push(p);
        }
        Ok(s)
    }

    /// 最近使ったファイルの先頭に入れる（同じものは 1 つにまとめる）。
    pub fn add_recent(&mut self, p: &std::path::Path) {
        let p = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        self.remove_recent(&p);
        self.recent.insert(0, p);
        self.recent.truncate(RECENT_MAX);
    }

    pub fn remove_recent(&mut self, p: &std::path::Path) {
        // Windows のファイル名は大文字と小文字を区別しない
        let key = |p: &std::path::Path| if cfg!(windows) { p.to_string_lossy().to_lowercase() } else { p.to_string_lossy().into_owned() };
        let k = key(p);
        self.recent.retain(|q| key(q) != k);
    }
    pub fn save(&self) {
        if let Some(path) = config_dir().map(|d| d.join("settings.json"))
            && let Ok(json) = serde_json::to_string_pretty(self)
        {
            let _ = vmon_core::write_atomic(&path, json.as_bytes());
        }
    }
}

/// 自動保存の中身: 編集中のレシピと、そのファイル・未保存かどうか、開いていたセットの未保存の変更。
///
/// 落ちたあとに起動すると、ファイルとのつながりと「未保存」の印ごと戻す。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub dirty: bool,
    pub recipe: Recipe,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<SetSession>,
    /// 未保存の変更があるファイルを、最後に読み書きしたときの中身の印（`stamp`）。外で変わったかを見分ける。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seen: BTreeMap<PathBuf, u64>,
}

/// ファイルの中身の印（FNV-1a）。読めなければ None。
pub fn stamp(path: &std::path::Path) -> Option<u64> {
    let data = std::fs::read(path).ok()?;
    Some(data.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetSession {
    pub path: PathBuf,
    /// セットのファイルに未保存の変更があればその中身。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<vmon_core::set::IconSet>,
    /// 未保存の変更がないときのセットの中身。ファイルが消えたり壊れたりしていても、アイコンの変更を戻せるようにする。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<vmon_core::set::IconSet>,
    /// 未保存の変更があるアイコン（レシピのファイルと中身）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub icons: Vec<(PathBuf, Recipe)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<usize>,
}

impl Session {
    pub fn has_unsaved(&self) -> bool {
        self.dirty || self.set.as_ref().is_some_and(|s| s.set.is_some() || !s.icons.is_empty())
    }
}

/// 自動保存を読む。前の版の自動保存（レシピだけ）も読む。
pub fn load_session() -> Option<Session> {
    let path = config_dir()?.join("autosave.json");
    let text = std::fs::read_to_string(&path).ok()?;
    if let Ok(s) = serde_json::from_str::<Session>(&text) {
        return Some(s);
    }
    match Recipe::from_json_str(&text) {
        Ok(recipe) => Some(Session { path: None, dirty: false, recipe, set: None, seen: BTreeMap::new() }),
        Err(_) => {
            backup_corrupt(&path);
            None
        }
    }
}

pub fn save_session(s: &Session) {
    if let Some(path) = config_dir().map(|d| d.join("autosave.json"))
        && let Ok(json) = serde_json::to_string_pretty(s)
    {
        let _ = vmon_core::write_atomic(&path, json.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_files_are_unique_newest_first_and_limited() {
        let mut s = Settings::default();
        for i in 0..12 {
            s.add_recent(&std::env::temp_dir().join(format!("i{i}.json")));
        }
        assert_eq!(s.recent.len(), RECENT_MAX);
        let old = s.recent[5].clone();
        s.add_recent(&old);
        assert_eq!((s.recent.len(), &s.recent[0]), (RECENT_MAX, &old));
        s.remove_recent(&old);
        assert!(!s.recent.contains(&old));
        // 書いて読んでも同じ。前の版の設定は、最後のファイルを引き継ぐ
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("last_path"));
        assert_eq!(Settings::parse(&json).unwrap().recent, s.recent);
        assert_eq!(Settings::parse(r#"{ "last_path": "a.json", "snap": 1.0 }"#).unwrap().recent, [PathBuf::from("a.json")]);
        assert!(Settings::parse(r#"{ "last_path": null }"#).unwrap().recent.is_empty());
    }
}
