//! アイコンセットの画面（下部の帯）: 一覧のサムネイル、共通パラメータの編集の取り込み、保存と一括書き出し。
//!
//! 開いているアイコンは「セットの値を当てたレシピ」として普通に編集し、変更のたびに
//! `IconSet::split` でレシピ側とセット側に書き分ける（どちらも保存までメモリ上）。

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, RichText};
use vmon_core::constraints::ConstraintState;
use vmon_core::recipe::{Num, Params, Recipe};
use vmon_core::render::{RenderOptions, render_icon};
use vmon_core::set::{ExportOptions, IconSet, SetIcon, export_set, load_icons, relative_path};
use vmon_core::{evaluate, write_atomic};

use crate::app::files::Leave;
use crate::app::{BG_LIGHT, FG_ON_LIGHT, VectorMonApp};
use crate::widgets::{COLOR_BAD, COLOR_DIM, COLOR_OK, COLOR_WARN};

pub struct Thumb {
    key: String,
    tex: Option<egui::TextureHandle>,
    /// エラーの数と、満たしていない拘束の数。
    errors: usize,
    violated: usize,
    /// 見た目の点検の注意と、にじむ辺（キャンバスの大きさで）の数。範囲の両端は重いので、開いたアイコンだけで調べる。
    looks: usize,
    pixels: usize,
}

impl Thumb {
    /// エラー（読めないものを含む）か。
    fn bad(&self) -> bool {
        self.errors > 0
    }
    /// エラーはないが注意があるか。
    fn warn(&self) -> bool {
        !self.bad() && self.violated + self.looks + self.pixels > 0
    }
}

/// 共通パラメータを変えたときなど、作り直すサムネイルが多いときに 1 フレームで作り直す数。残りは次のフレームへ。
const THUMBS_PER_FRAME: usize = 4;

pub struct SetState {
    pub path: PathBuf,
    pub set: IconSet,
    pub icons: Vec<SetIcon>,
    pub current: Option<usize>,
    pub icon_dirty: Vec<bool>,
    pub set_dirty: bool,
    /// 開いたとき・保存したときの内容（元に戻して同じになったら、未保存の印を消す）。
    saved_set: IconSet,
    saved_icons: Vec<Option<Recipe>>,
    thumbs: Vec<Option<Thumb>>,
    pub thumb_px: u32,
    pub export: ExportOptions,
    /// バリエーションの窓を開いているか、足す名前の入力欄、帯のサムネイルに当てているもの（None なら元の値）。
    pub variants_open: bool,
    pub new_variant: String,
    pub preview_variant: Option<usize>,
}

/// セットのファイルを読む。同じファイルを指すアイコンは 1 つにまとめる（まとめた数も返す）。
fn read_set(path: &Path) -> Result<(IconSet, usize), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{} を読めません: {e}", path.display()))?;
    let mut set = IconSet::from_json_str(&text)?;
    let n = set.dedup_icons(path);
    Ok((set, n))
}

impl SetState {
    /// `set` を、並んだアイコンをファイルから読んで開いた状態にする（未保存の変更なし）。
    fn new(path: PathBuf, set: IconSet) -> Self {
        let icons = load_icons(&set, &path);
        let mut st = SetState {
            path,
            saved_set: set.clone(),
            saved_icons: icons.iter().map(|i| i.recipe.clone().ok()).collect(),
            set,
            icons,
            current: None,
            icon_dirty: Vec::new(),
            set_dirty: false,
            thumbs: Vec::new(),
            thumb_px: 48,
            export: ExportOptions { sheet: true, foreground: FG_ON_LIGHT, ..Default::default() },
            variants_open: false,
            new_variant: String::new(),
            preview_variant: None,
        };
        st.reset_lists();
        st
    }
    pub fn any_dirty(&self) -> bool {
        self.set_dirty || self.icon_dirty.iter().any(|d| *d)
    }
    fn reset_lists(&mut self) {
        self.icon_dirty.resize(self.icons.len(), false);
        self.thumbs.clear();
        self.thumbs.resize_with(self.icons.len(), || None);
    }
}

impl VectorMonApp {
    pub fn open_set(&mut self, path: PathBuf) {
        self.go(Leave::OpenSet(path));
    }

    pub(crate) fn open_set_now(&mut self, path: PathBuf) {
        // 区切りを正規化した絶対パスにする（ファイルダイアログの初期フォルダに使うため）
        let path = std::path::absolute(&path).unwrap_or(path);
        match read_set(&path) {
            Ok((set, merged)) => {
                let st = SetState::new(path.clone(), set);
                let n = st.icons.len();
                self.mark_set_seen(&st);
                let first = st.icons.iter().position(|i| i.recipe.is_ok());
                let bad = st.icons.iter().filter(|i| i.recipe.is_err()).count();
                self.set = Some(st);
                self.settings.add_recent(&path);
                match first {
                    Some(i) => self.open_set_icon(i),
                    // 前に開いていたレシピを残すと、セットのものに見えてしまう
                    None => self.load_recipe_fresh(Recipe::default(), None),
                }
                let mut msg = format!("セット {} を開きました（アイコン {n}）", path.display());
                if bad > 0 {
                    msg += &format!("。読めないレシピが {bad} 個あります");
                }
                if merged > 0 {
                    msg += &format!("。同じファイルが重ねて書かれていたので、{merged} 個を省きました");
                }
                self.set_status(bad == 0, msg);
            }
            Err(e) => self.set_status(false, e),
        }
    }

    /// セットのファイルと、並んだアイコンの今の中身を「見たもの」として覚える。
    fn mark_set_seen(&mut self, st: &SetState) {
        self.mark_seen(&st.path);
        for i in &st.icons {
            self.mark_seen(&i.path);
        }
    }

    /// 自動保存からセットを戻す: ファイルから開き、未保存だった変更を重ねる。
    ///
    /// セットのファイルが消えたり壊れたりしていても、未保存の変更があれば控えから組み立てる。
    /// 控えはこのあと上書きされるので、ここで戻せなかった変更は失われる。
    /// `current` は開いていたアイコンのファイル、`seen` は前回最後に見たときのファイルの印。
    pub fn restore_set_session(&mut self, ss: crate::storage::SetSession, current: Option<&Path>, seen: &std::collections::BTreeMap<PathBuf, u64>) {
        let file = read_set(&ss.path);
        if ss.set.is_none() && ss.icons.is_empty() {
            // 未保存の変更はない: ファイルから開くだけ
            match file {
                Ok(_) => {
                    self.open_set_now(ss.path);
                    let i = self.set.as_ref().and_then(|st| st.icons.iter().position(|i| Some(i.path.as_path()) == current && i.recipe.is_ok()));
                    if let Some(i) = i {
                        self.open_set_icon(i);
                    }
                }
                Err(e) => self.set_status(false, format!("前回のセットを開けません: {e}")),
            }
            return;
        }
        let edited = ss.set.is_some();
        let dir = ss.path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let from_file = file.as_ref().ok().map(|(s, _)| s.clone());
        let set = ss.set.or_else(|| from_file.clone()).or(ss.base).unwrap_or_default();
        let mut st = SetState::new(ss.path.clone(), set);
        // 比べる相手はファイルの内容。読めなければ空にして、保存で必ず書き直す
        st.saved_set = from_file.unwrap_or_default();
        let mut n = usize::from(edited);
        let mut back = 0;
        for (p, r) in ss.icons {
            let i = match st.icons.iter().position(|i| i.path == p) {
                Some(i) => i,
                None => {
                    // 外でセットから外されていた: 変更を失わないように一覧へ戻す
                    let rel = relative_path(&dir, &p);
                    st.set.icons.push(rel.clone());
                    st.saved_icons.push(std::fs::read_to_string(&p).ok().and_then(|t| Recipe::from_json_str(&t).ok()));
                    st.icons.push(SetIcon { rel, path: p, recipe: Err(String::new()) });
                    back += 1;
                    st.icons.len() - 1
                }
            };
            st.icons[i].recipe = Ok(r);
            st.reset_lists();
            st.icon_dirty[i] = true;
            n += 1;
        }
        st.set_dirty = st.set != st.saved_set;
        self.mark_set_seen(&st);
        // 前回の変更は、前回見た内容をもとにしている。そのあと外で変わっていたら、保存のときに確かめる
        for (p, h) in seen {
            let based = if *p == st.path { edited || file.is_err() } else { st.icons.iter().zip(&st.icon_dirty).any(|(i, d)| *d && i.path == *p) };
            if based {
                self.seen.insert(p.clone(), *h);
            }
        }
        let cur = st.icons.iter().position(|i| Some(i.path.as_path()) == current && i.recipe.is_ok());
        let first = st.icons.iter().position(|i| i.recipe.is_ok());
        self.set = Some(st);
        self.settings.add_recent(&ss.path);
        match cur.or(first) {
            Some(i) => self.open_set_icon(i),
            None => self.load_recipe_fresh(Recipe::default(), None),
        }
        self.dirty = true;
        let mut msg = format!("前回の保存していない変更を戻しました（{n} 件。保存するまでファイルは前のままです）");
        if let Err(e) = &file {
            msg += &format!("。セットのファイルを開けないので、控えから組み立てました。保存するとファイルを作り直します（{e}）");
        } else if back > 0 {
            msg += &format!("。セットから外されていたアイコン {back} 個は、変更を失わないように一覧へ戻しました");
        }
        self.set_status(file.is_ok() && back == 0, msg);
    }

    /// セットのアイコン i を編集対象にする（Undo の履歴はアイコンごとに区切る）。
    pub fn open_set_icon(&mut self, i: usize) {
        let Some(st) = &mut self.set else { return };
        let Some(Ok(raw)) = st.icons.get(i).map(|x| &x.recipe) else { return };
        let applied = st.set.apply(raw);
        st.current = Some(i);
        let path = st.icons[i].path.clone();
        let dirty = st.icon_dirty[i] || st.set_dirty;
        self.load_recipe_fresh(applied, Some(path));
        self.dirty = dirty;
    }

    /// 編集のたびに呼ぶ: 開いているアイコンの変更をレシピ側とセット側に書き分ける。
    pub fn sync_set(&mut self) {
        let Some(st) = &mut self.set else { return };
        let Some(c) = st.current else { return };
        let Ok(orig) = &st.icons[c].recipe else { return };
        let (raw, shared, colors) = st.set.split(&self.recipe, orig);
        if colors != st.set.colors {
            st.set.colors = colors;
        }
        if &raw != orig {
            st.icons[c].recipe = Ok(raw);
        }
        if shared != st.set.parameters {
            st.set.parameters = shared;
        }
        st.icon_dirty[c] = st.icons[c].recipe.as_ref().ok() != st.saved_icons[c].as_ref();
        st.set_dirty = st.set != st.saved_set;
    }

    pub fn close_set(&mut self) {
        self.go(Leave::CloseSet);
    }

    pub(crate) fn close_set_now(&mut self) {
        // 開いていたアイコンは単体のレシピとして開き直す（保存せずに閉じることもあるので、ファイルの内容で）
        let cur = self.set.as_ref().and_then(|s| s.current.map(|c| s.icons[c].path.clone()));
        self.set = None;
        let read = cur.and_then(|p| std::fs::read_to_string(&p).ok().and_then(|t| Recipe::from_json_str(&t).ok()).map(|r| (r, p)));
        match read {
            Some((r, p)) => {
                self.mark_seen(&p);
                self.load_recipe_fresh(r, Some(p));
            }
            None => self.load_recipe_fresh(Recipe::default(), None),
        }
        self.set_status(true, "セットを閉じました");
    }

    /// 今のレシピを最初の 1 個にして、セットを作る（レシピが未保存なら、先に保存先を決める）。
    pub fn create_set_dialog(&mut self) {
        if self.path.is_none() || self.dirty {
            self.save(false);
            if self.path.is_none() || self.dirty {
                return;
            }
        }
        let Some(icon) = self.path.clone() else { return };
        let dir = icon.parent().unwrap_or(Path::new(".")).to_path_buf();
        let Some(p) = crate::dialog::file_dialog()
            .set_title("セットのファイルの保存先（アイコンのファイルとは別の名前で）")
            .add_filter("セット JSON", &["json"])
            .set_directory(&dir)
            .set_file_name("my-set.json")
            .save_file()
        else {
            return;
        };
        self.create_set(p);
    }

    /// 保存済みの今のレシピから、`path` にセットのファイルを作って開く。
    pub(crate) fn create_set(&mut self, path: PathBuf) {
        let Some(icon) = self.path.clone().filter(|_| !self.has_unsaved()) else {
            self.set_status(false, "今のレシピを保存してから、セットを作ってください");
            return;
        };
        if path.exists() {
            self.set_status(false, format!("{} はもうあります。上書きしないので、別の名前にしてください", path.display()));
            return;
        }
        let path = std::path::absolute(&path).unwrap_or(path);
        let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
        // どのアイコンでもそろえたい値だけを、はじめから共通にする（ほかは「共通に」で足せる）
        let shared = self.recipe.parameters.0.iter().filter(|p| ["stroke_width", "padding", "radius"].contains(&p.name.as_str())).cloned();
        let set = IconSet {
            name: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            parameters: Params(shared.collect()),
            icons: vec![relative_path(&dir, &icon)],
            ..Default::default()
        };
        match write_atomic(&path, set.to_json_pretty().as_bytes()) {
            Ok(()) => {
                self.open_set_now(path);
                self.set_status(true, "セットを作りました。下の帯の「新しいアイコン...」「追加...」でアイコンを足せます");
            }
            Err(e) => self.set_status(false, format!("保存できません: {e}")),
        }
    }

    fn new_icon_dialog(&mut self) {
        let Some(st) = &self.set else { return };
        let dir = st.icons.last().and_then(|i| i.path.parent()).or(st.path.parent()).unwrap_or(Path::new("."));
        let dir = std::path::absolute(dir).unwrap_or(dir.to_path_buf());
        if let Some(p) = crate::dialog::file_dialog()
            .set_title("新しいアイコンの保存先（ファイル名がアイコンの名前になります）")
            .add_filter("レシピ JSON", &["json"])
            .set_directory(dir)
            .set_file_name("new-icon.json")
            .save_file()
        {
            self.new_icon(p);
        }
    }

    /// 空のアイコンを `path` に作り、セットに加えて開く。
    pub(crate) fn new_icon(&mut self, path: PathBuf) {
        let Some(st) = &self.set else { return };
        if path.exists() {
            self.set_status(false, format!("{} はもうあります。上書きしないので、別の名前にするか、「追加...」で加えてください", path.display()));
            return;
        }
        let mut r = Recipe { name: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), ..Default::default() };
        // 大きさは今のアイコンに合わせ、共通の値は全部使えるようにしておく
        if let (Num::Lit(w), Num::Lit(h)) = (&self.recipe.canvas.width, &self.recipe.canvas.height) {
            (r.canvas.width, r.canvas.height) = (Num::Lit(*w), Num::Lit(*h));
        }
        for p in &st.set.parameters.0 {
            match r.parameters.get_mut(&p.name) {
                Some(q) => *q = p.clone(),
                None => r.parameters.0.push(p.clone()),
            }
        }
        r.colors.extend(st.set.colors.clone());
        match write_atomic(&path, r.to_json_pretty().as_bytes()) {
            Ok(()) => self.add_icon(path),
            Err(e) => self.set_status(false, format!("保存できません: {e}")),
        }
    }

    /// セットの名前を変える（Undo の対象外）。
    pub fn rename_set(&mut self, name: &str) {
        let Some(st) = &mut self.set else { return };
        st.set.name = name.trim().to_string();
        st.set_dirty = true;
        self.dirty = true;
        self.touch_autosave();
    }

    /// セットの変更をすべて保存する（変更のあったレシピとセットのファイル）。
    pub fn save_set(&mut self) {
        let drawn = self.history.can_undo();
        let Some(st) = &mut self.set else { return };
        if st.current.is_none() && drawn {
            // どのアイコンのものでもない図形なので、書く先がない。保存したことにして失わせない
            self.set_status(false, "開いているアイコンがないので保存できません。「名前を付けて保存...」でファイルにしてから、「追加...」でセットに加えてください");
            return;
        }
        let mut targets: Vec<PathBuf> = st.icons.iter().zip(&st.icon_dirty).filter(|(i, d)| **d && i.recipe.is_ok()).map(|(i, _)| i.path.clone()).collect();
        if st.set_dirty {
            targets.push(st.path.clone());
        }
        // 1 つでも外で変わっていたら、何も書かずに確かめる
        if self.ask_conflict(targets) {
            return;
        }
        let Some(st) = &mut self.set else { return };
        let mut written = Vec::new();
        let mut n = 0;
        let mut errs = Vec::new();
        for i in 0..st.icons.len() {
            if !st.icon_dirty[i] {
                continue;
            }
            if let Ok(r) = &st.icons[i].recipe {
                match write_atomic(&st.icons[i].path, r.to_json_pretty().as_bytes()) {
                    Ok(()) => {
                        st.icon_dirty[i] = false;
                        written.push(st.icons[i].path.clone());
                        st.saved_icons[i] = Some(r.clone());
                        n += 1;
                    }
                    Err(e) => errs.push(format!("{}: {e}", st.icons[i].path.display())),
                }
            }
        }
        if st.set_dirty {
            match write_atomic(&st.path, st.set.to_json_pretty().as_bytes()) {
                Ok(()) => {
                    st.set_dirty = false;
                    written.push(st.path.clone());
                    st.saved_set = st.set.clone();
                    n += 1;
                }
                Err(e) => errs.push(format!("{}: {e}", st.path.display())),
            }
        }
        for p in &written {
            self.mark_seen(p);
        }
        if errs.is_empty() {
            self.dirty = false;
            self.set_status(true, format!("セットを保存しました（{n} ファイル）"));
        } else {
            self.set_status(false, format!("保存できないファイルがあります: {}", errs.join(" / ")));
        }
    }

    /// パラメータをセット共通にする（true）／外して個別の値にする（false）。この操作は Undo の対象外。
    pub fn set_param_shared(&mut self, name: &str, to_shared: bool) {
        let Some(st) = &mut self.set else { return };
        let msg = if to_shared {
            let Some(p) = self.recipe.parameters.get(name).cloned() else { return };
            st.set.parameters.0.push(p);
            format!("${name} をセット共通にしました（同じ名前を持つアイコンはこの値になります）")
        } else {
            st.set.parameters.0.retain(|p| p.name != name);
            format!("${name} をセット共通から外しました（このアイコンでは今の値を使います）")
        };
        st.set_dirty = true;
        self.dirty = true;
        self.sync_set();
        self.set_status(true, msg);
    }

    /// 色をセット共通にする（true）／外して個別にする（false）。Undo の対象外。
    pub fn set_color_shared(&mut self, name: &str, to_shared: bool) {
        let Some(st) = &mut self.set else { return };
        let msg = if to_shared {
            let Some(v) = self.recipe.colors.get(name).cloned() else { return };
            st.set.colors.insert(name.to_string(), v);
            format!("色 ${name} をセット共通にしました")
        } else {
            st.set.colors.remove(name);
            format!("色 ${name} をセット共通から外しました（このアイコンでは今の色を使います）")
        };
        st.set_dirty = true;
        self.dirty = true;
        self.sync_set();
        self.set_status(true, msg);
    }

    fn add_icon_dialog(&mut self) {
        let Some(st) = &self.set else { return };
        let dir = st.path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let Some(p) = crate::dialog::file_dialog().add_filter("レシピ JSON", &["json"]).set_directory(&dir).pick_file() else {
            return;
        };
        self.add_icon(p);
    }

    /// レシピのファイルをセットに加えて開く。
    pub(crate) fn add_icon(&mut self, p: PathBuf) {
        let p = std::path::absolute(&p).unwrap_or(p);
        let Some(st) = &self.set else { return };
        let dir = st.path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let rel = relative_path(&dir, &p);
        // 同じファイルを 2 つ並べると、保存のときに片方の変更がもう片方で消える
        if let Some(i) = st.icons.iter().position(|i| relative_path(&dir, &i.path).eq_ignore_ascii_case(&rel)) {
            if st.current != Some(i) {
                self.open_set_icon(i);
            }
            self.set_status(false, format!("{rel} は、もうこのセットに入っています"));
            return;
        }
        let recipe = std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| Recipe::from_json_str(&t));
        let ok = recipe.is_ok();
        self.mark_seen(&p);
        let st = self.set.as_mut().unwrap();
        st.set.icons.push(rel.clone());
        st.saved_icons.push(recipe.clone().ok());
        st.icons.push(SetIcon { rel: rel.clone(), path: p, recipe });
        st.set_dirty = true;
        st.reset_lists();
        let i = st.icons.len() - 1;
        if ok {
            self.open_set_icon(i);
        }
        self.dirty = true;
        self.set_status(ok, format!("セットに {rel} を追加しました"));
    }

    fn remove_current_icon(&mut self) {
        let Some(st) = &mut self.set else { return };
        let Some(c) = st.current else { return };
        if st.icons.len() == 1 {
            self.set_status(false, "最後の 1 個は外せません。先に別のアイコンを足してください");
            return;
        }
        if st.icon_dirty[c] {
            self.set_status(false, "このアイコンに未保存の変更があります。保存してから外してください");
            return;
        }
        let rel = st.set.icons.remove(c);
        st.icons.remove(c);
        st.icon_dirty.remove(c);
        st.saved_icons.remove(c);
        st.set_dirty = true;
        st.current = None;
        st.reset_lists();
        let next = st.icons.iter().position(|i| i.recipe.is_ok());
        match next {
            Some(i) => self.open_set_icon(i),
            None => self.load_recipe_fresh(Recipe::default(), None),
        }
        self.dirty = true;
        self.set_status(true, format!("セットから {rel} を外しました（ファイルは残っています）"));
    }

    fn export_set_dialog(&mut self) {
        let Some(st) = &self.set else { return };
        let start = st.path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let Some(dir) = crate::dialog::file_dialog().set_directory(&start).pick_folder() else { return };
        let rep = export_set(&st.set, &st.icons, &dir, &st.export);
        let mut msg = format!("{} ファイルを書き出しました: {}", rep.written.len(), dir.display());
        if !rep.warnings.is_empty() {
            msg += &format!("（注意: {}）", rep.warnings.iter().map(|(n, m)| format!("{n} {m}")).collect::<Vec<_>>().join("、"));
        }
        if !rep.failed.is_empty() {
            msg += &format!("（失敗: {}）", rep.failed.iter().map(|(n, m)| format!("{n} {m}")).collect::<Vec<_>>().join("、"));
        }
        self.set_status(rep.failed.is_empty(), msg);
    }
}

/// 下部の帯。セットを開いていないときは何も描かない。
pub fn set_bar(app: &mut VectorMonApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    if app.set.is_none() {
        return;
    }
    // 開いているアイコンの見た目の点検は、右の欄と同じもの（重いレシピでは編集が止まるまで待つ）を使う
    let cur_looks = app.looks().0.issues.len();
    let Some(st) = &mut app.set else { return };
    let mut open: Option<usize> = None;
    let mut action: Option<&str> = None;
    // 窓の幅に入りきらないときは折り返す（右の端のボタンが押せなくならないように）
    ui.horizontal_wrapped(|ui| {
        let name = if st.set.name.is_empty() { "セット" } else { st.set.name.as_str() };
        ui.label(RichText::new(format!("{name}{}", if st.any_dirty() { " *" } else { "" })).strong());
        let made: Vec<&Thumb> = st.thumbs.iter().flatten().collect();
        let (bad, warn) = (made.iter().filter(|t| t.bad()).count(), made.iter().filter(|t| t.warn()).count());
        let (text, col) = match (bad, warn) {
            (0, 0) => ("✔ 点検の注意なし".to_string(), COLOR_OK),
            (0, w) => (format!("⚠ 注意のあるアイコン {w}"), COLOR_WARN),
            (b, w) => (format!("✖ エラー {b}・注意 {w}"), COLOR_BAD),
        };
        ui.label(RichText::new(text).color(col).small()).on_hover_text(
            "各アイコンのエラー・満たしていない拘束・見た目の点検・にじむ辺（キャンバスの大きさ）。範囲の両端は、開いたアイコンの右の欄で調べます",
        );
        let shared: Vec<String> = st.set.parameters.0.iter().map(|p| format!("${}={}", p.name, p.value.to_text())).collect();
        ui.label(RichText::new(format!("共通: {}", shared.join(" "))).color(COLOR_DIM).small())
            .on_hover_text("セット共通のパラメータ。パラメータ欄で「セット」の印が付いた値を変えると、全アイコンに反映されます");
        ui.separator();
        if ui.button("保存").on_hover_text("変更のあったレシピとセットのファイルを保存（Ctrl+S）").clicked() {
            action = Some("save");
        }
        if ui.button("一括書き出し...").clicked() {
            action = Some("export");
        }
        ui.checkbox(&mut st.export.svg, "SVG");
        ui.checkbox(&mut st.export.outline_svg, "輪郭 SVG");
        let png_label = if st.export.png_sizes.is_empty() {
            "PNG: なし".to_string()
        } else {
            format!("PNG: {}", st.export.png_sizes.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(", "))
        };
        ui.menu_button(png_label, |ui| {
            ui.label(RichText::new("2 つ以上選ぶと name-16.png のように大きさを付けます").small());
            for s in [16u32, 20, 24, 32, 48, 64, 128, 256, 512] {
                let mut on = st.export.png_sizes.contains(&s);
                if ui.checkbox(&mut on, format!("{s} px")).changed() {
                    st.export.png_sizes.retain(|x| *x != s);
                    if on {
                        st.export.png_sizes.push(s);
                        st.export.png_sizes.sort_unstable();
                    }
                }
            }
        });
        ui.checkbox(&mut st.export.sprite, "スプライト").on_hover_text("全アイコンの <symbol> を集めた sprite.svg（<use href=\"sprite.svg#名前\"/> で使う）");
        ui.checkbox(&mut st.export.sheet, "一覧ページ").on_hover_text("preview.html: 明・暗の背景と 16・24・32・48 px で並べた確認用のページ");
        ui.checkbox(&mut st.export.types, "型定義").on_hover_text("icons.d.ts: アイコン名の型（TypeScript）。名前は sprite.svg の id と同じです");
        if !st.set.variants.is_empty() {
            ui.checkbox(&mut st.export.variants, "バリエーションも").on_hover_text("name-thin.svg のように、バリエーションごとのファイルも書き出します");
        }
        if ui.button("バリエーション...").on_hover_text("共通パラメータの一部を別の値にした、名前付きの組（細字・太字など）").clicked() {
            st.variants_open = !st.variants_open;
        }
        ui.separator();
        if ui.button("新しいアイコン...").on_hover_text("空のアイコンのファイルを作って、セットに加える").clicked() {
            action = Some("new");
        }
        if ui.button("追加...").on_hover_text("すでにあるレシピのファイルをセットに加える").clicked() {
            action = Some("add");
        }
        if ui.add_enabled(st.current.is_some(), egui::Button::new("外す")).on_hover_text("開いているアイコンをセットの一覧から外す（ファイルは消しません）").clicked() {
            action = Some("remove");
        }
        ui.separator();
        egui::ComboBox::from_id_salt("thumb_px")
            .selected_text(format!("{} px", st.thumb_px))
            .width(70.0)
            .show_ui(ui, |ui| {
                for s in [16, 24, 32, 48, 64] {
                    ui.selectable_value(&mut st.thumb_px, s, format!("{s} px"));
                }
            });
        if ui.button("閉じる").clicked() {
            action = Some("close");
        }
    });
    let px = st.thumb_px;
    let ppp = ctx.pixels_per_point();
    let mut budget = THUMBS_PER_FRAME;
    let mut pending = false;
    let shown = st.preview_variant.and_then(|k| st.set.variants.get(k)).map(|v| st.set.with_variant(v));
    egui::ScrollArea::horizontal().show(ui, |ui| {
        ui.horizontal(|ui| {
            for i in 0..st.icons.len() {
                // サムネイル: 開いているアイコンは編集中のレシピ、それ以外はセットの値を当てたもの
                // （バリエーションを見ているときは、開いているアイコンにもその値を当てる）
                let applied = match (&st.icons[i].recipe, st.current == Some(i), &shown) {
                    (Ok(r), _, Some(v)) => Some(v.apply(r)),
                    (Ok(_), true, None) => Some(app.recipe.clone()),
                    (Ok(r), false, None) => Some(st.set.apply(r)),
                    (Err(_), _, _) => None,
                };
                let key = applied.as_ref().map(|r| r.to_json_pretty() + &px.to_string()).unwrap_or_default();
                let cur = st.current == Some(i);
                if st.thumbs[i].as_ref().is_none_or(|t| t.key != key) {
                    // 開いているアイコンと、まだないものはすぐ作る。古いものの作り直しは 1 フレームに数個まで
                    let old = st.thumbs[i].is_some() && !cur;
                    if !old || budget > 0 {
                        budget -= usize::from(old);
                        st.thumbs[i] = Some(make_thumb(ctx, i, applied.as_ref(), px, key, (cur && shown.is_none()).then_some(cur_looks)));
                    } else {
                        pending = true;
                    }
                }
                let t = st.thumbs[i].as_ref().unwrap();
                let frame = egui::Frame::NONE
                    .fill(Color32::from_rgb(BG_LIGHT[0], BG_LIGHT[1], BG_LIGHT[2]))
                    .inner_margin(6.0)
                    .corner_radius(4.0)
                    .stroke(if cur { egui::Stroke::new(2.0, Color32::from_rgb(96, 165, 250)) } else { egui::Stroke::NONE });
                let resp = ui
                    .vertical(|ui| {
                        frame.show(ui, |ui| {
                            let side = (px.max(32) as f32).max(px as f32);
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
                            match &t.tex {
                                Some(tex) => {
                                    let size = tex.resolution_vec2() / ppp;
                                    let r = egui::Rect::from_center_size(rect.center(), size);
                                    ui.painter().image(tex.id(), r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                                }
                                None => {
                                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "×", egui::FontId::proportional(20.0), COLOR_BAD);
                                }
                            }
                        });
                        let stem = st.icons[i].stem();
                        let dirty = if st.icon_dirty[i] { " *" } else { "" };
                        let (dot, col) = if st.icons[i].recipe.is_err() || t.bad() {
                            ("✖", COLOR_BAD)
                        } else if t.warn() {
                            ("⚠", COLOR_WARN)
                        } else {
                            ("✔", COLOR_OK)
                        };
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(dot).color(col).small());
                            ui.label(RichText::new(format!("{stem}{dirty}")).small().strong_if(cur));
                        });
                    })
                    .response
                    .interact(egui::Sense::click());
                let hover = match &st.icons[i].recipe {
                    Err(e) => format!("{}\n読めません: {e}", st.icons[i].rel),
                    Ok(_) => format!(
                        "{}\nエラー {}・満たしていない拘束 {}・見た目の注意 {}・にじむ辺 {}",
                        st.icons[i].rel, t.errors, t.violated, t.looks, t.pixels
                    ),
                };
                if resp.on_hover_text(hover).clicked() && !cur && st.icons[i].recipe.is_ok() {
                    open = Some(i);
                }
            }
        });
    });
    if pending {
        ctx.request_repaint();
    }
    match action {
        Some("save") => app.save_set(),
        Some("export") => app.export_set_dialog(),
        Some("new") => app.new_icon_dialog(),
        Some("add") => app.add_icon_dialog(),
        Some("remove") => app.remove_current_icon(),
        Some("close") => app.close_set(),
        _ => {}
    }
    if let Some(i) = open {
        app.open_set_icon(i);
    }
}

/// バリエーションの窓: 名前の一覧と、共通パラメータのうち別の値にするもの。Undo の対象外（共通にする・外すと同じ）。
pub fn variants_window(app: &mut VectorMonApp, ctx: &egui::Context) {
    use vmon_core::set::{Variant, check_variant_name};
    let Some(st) = app.set.as_mut().filter(|s| s.variants_open) else { return };
    let before = st.set.variants.clone();
    let mut open = true;
    let mut error = None;
    egui::Window::new("バリエーション").open(&mut open).default_pos([460.0, 120.0]).default_width(360.0).show(ctx, |ui| {
        ui.label(RichText::new("印を付けた共通パラメータだけを、その値にします。印のないものは共通の値のままです。").color(COLOR_DIM).small());
        if st.set.parameters.0.is_empty() {
            ui.label("共通パラメータがありません。パラメータ欄の「共通に」で作ります。");
        }
        let mut remove = None;
        for k in 0..st.set.variants.len() {
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(RichText::new(&st.set.variants[k].name).strong());
                let mut on = st.preview_variant == Some(k);
                if ui.checkbox(&mut on, "帯で見る").on_hover_text("帯のサムネイルと点検の印を、この値で作ります（編集中のキャンバスは変わりません）").changed() {
                    st.preview_variant = on.then_some(k);
                }
                if ui.small_button("×").on_hover_text("このバリエーションを消す").clicked() {
                    remove = Some(k);
                }
            });
            for p in &st.set.parameters.0 {
                let list = &mut st.set.variants[k].parameters.0;
                let at = list.iter().position(|q| q.name == p.name);
                ui.horizontal(|ui| {
                    let mut on = at.is_some();
                    if ui.checkbox(&mut on, format!("${}", p.name)).changed() {
                        match at {
                            Some(j) => {
                                list.remove(j);
                            }
                            // 範囲などは共通パラメータのものを使うので、値だけを持つ
                            None => list.push(vmon_core::recipe::Param { name: p.name.clone(), value: p.value.clone(), min: None, max: None, step: None, group: None }),
                        }
                    } else if let Some(q) = at.map(|j| &mut list[j]) {
                        match &mut q.value {
                            Num::Lit(v) => {
                                let (lo, hi) = (p.min.unwrap_or(f64::NEG_INFINITY), p.max.unwrap_or(f64::INFINITY));
                                ui.add(egui::DragValue::new(v).speed(p.step.unwrap_or(0.1) / 4.0).range(lo..=hi).clamp_existing_to_range(false).max_decimals(4));
                            }
                            Num::Expr(s) => {
                                ui.label(RichText::new(s.as_str()).monospace());
                            }
                        }
                    }
                    ui.label(RichText::new(format!("共通 {}", p.value.to_text())).color(COLOR_DIM).small());
                });
            }
        }
        // 画面で変えられない値（セットのファイルに書いた、共通でないパラメータと色）があることは知らせる
        for v in &st.set.variants {
            let mut others: Vec<String> = v.parameters.0.iter().filter(|q| st.set.parameters.get(&q.name).is_none()).map(|q| format!("${} = {}", q.name, q.value.to_text())).collect();
            others.extend(v.colors.iter().map(|(k, c)| format!("色 ${k} = {c}")));
            if !others.is_empty() {
                ui.label(RichText::new(format!("{}: ほかに {}（セットのファイルで変えます）", v.name, others.join("、"))).color(COLOR_DIM).small());
            }
        }
        if let Some(k) = remove {
            st.set.variants.remove(k);
            st.preview_variant = None;
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut st.new_variant).desired_width(140.0).hint_text("例: thin"));
            if ui.button("足す").clicked() {
                let name = st.new_variant.trim().to_string();
                if let Err(m) = check_variant_name(&name) {
                    error = Some(m);
                } else if st.set.variants.iter().any(|v| v.name.eq_ignore_ascii_case(&name)) {
                    error = Some(format!("バリエーション「{name}」はもうあります"));
                } else {
                    st.set.variants.push(Variant { name, ..Default::default() });
                    st.new_variant.clear();
                }
            }
        });
    });
    st.variants_open = open;
    if st.set.variants.is_empty() {
        st.export.variants = false;
    }
    if st.set.variants != before {
        st.set_dirty = true;
        app.dirty = true;
        app.touch_autosave();
    }
    if let Some(m) = error {
        app.set_status(false, m);
    }
}

/// `looks` があれば見た目の点検の数としてそれを使う（開いているアイコンは右の欄の結果を使い、二重に計算しない）。
fn make_thumb(ctx: &egui::Context, i: usize, recipe: Option<&Recipe>, px: u32, key: String, looks: Option<usize>) -> Thumb {
    let Some(r) = recipe else {
        return Thumb { key, tex: None, errors: 1, violated: 0, looks: 0, pixels: 0 };
    };
    let ev = evaluate(r);
    let errors = ev.error_count();
    let violated = ev
        .constraints
        .iter()
        .filter(|c| c.state != ConstraintState::Satisfied && r.constraints[c.index].enabled)
        .count();
    // 1 画素 = 画面の 1 ピクセルで表示する（小さいサイズの見え方をそのまま確かめるため）
    let opts = RenderOptions { foreground: FG_ON_LIGHT, background: Some(ev.background.unwrap_or(BG_LIGHT)) };
    let tex = render_icon(&ev, px, &opts).map(|pm| {
        let img = egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data());
        ctx.load_texture(format!("set-thumb-{i}"), img, egui::TextureOptions::NEAREST)
    });
    let looks = looks.unwrap_or_else(|| vmon_core::looks::check_looks(r, &ev).issues.len());
    let natural = ev.width.max(ev.height).round().max(1.0) as u32;
    let pixels = vmon_core::pixel::check_pixels(r, &ev, natural).issues.len();
    Thumb { key, tex, errors, violated, looks, pixels }
}

trait StrongIf {
    fn strong_if(self, b: bool) -> Self;
}
impl StrongIf for RichText {
    fn strong_if(self, b: bool) -> Self {
        if b { self.strong() } else { self }
    }
}
