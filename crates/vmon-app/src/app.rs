//! アプリの状態と操作。レシピが正本で、変更のたびに評価し直す。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use vmon_core::recipe::Recipe;
use vmon_core::render::{RenderOptions, png_bytes};
use vmon_core::samples::SAMPLES;
use vmon_core::solve::solve;
use vmon_core::svg::to_svg;
use vmon_core::{Evaluation, evaluate, write_atomic};

use crate::APP_TITLE;
use crate::canvas::{CanvasState, show_canvas};
use crate::panels;
use crate::storage::{self, Settings};
use crate::widgets::{COLOR_BAD, COLOR_DIM, COLOR_OK, COLOR_WARN, setup_style};

pub const GUIDE: &str = include_str!("../../../docs/recipe-guide.md");

/// スナップ刻みの選択肢（0 はなし）。
pub const SNAP_STEPS: &[f64] = &[0.0, 0.25, 0.5, 1.0];

/// 前景色（currentColor）を明背景・暗背景で使い分ける。
pub const FG_ON_LIGHT: [u8; 4] = [17, 24, 39, 255];
pub const FG_ON_DARK: [u8; 4] = [243, 244, 246, 255];
pub const BG_LIGHT: [u8; 4] = [255, 255, 255, 255];
pub const BG_DARK: [u8; 4] = [17, 24, 39, 255];

/// スナップショット式の Undo / Redo（レシピは小さいので全体を持つ）。
#[derive(Default)]
pub struct History {
    undo: Vec<Recipe>,
    redo: Vec<Recipe>,
}

impl History {
    const MAX: usize = 200;
    fn push(&mut self, r: Recipe) {
        if self.undo.last() == Some(&r) {
            return;
        }
        self.undo.push(r);
        if self.undo.len() > Self::MAX {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[derive(Default)]
pub struct JsonWindow {
    pub open: bool,
    pub text: String,
    pub message: Option<(bool, String)>,
}

/// 「文字をパスにする」のウィンドウの中身。
pub struct TextWindow {
    pub text: String,
    pub size: f64,
    pub x: f64,
    pub y: f64,
}

pub struct VectorMonApp {
    pub recipe: Recipe,
    pub ev: Evaluation,
    /// レシピが変わるたびに増える（テクスチャの作り直し判定用）。
    pub rev: u64,
    pub history: History,
    /// 連続操作（ドラッグ・スライダー）を 1 回の Undo にまとめるためのキー。
    edit_key: Option<String>,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub selected: Option<usize>,
    /// Ctrl+クリックで選んだ 2 つ目の図形（関係を付ける相手）。
    pub selected2: Option<usize>,
    /// まとめて選んだほかの図形（`multi_for` が `selected` と同じときだけ有効。選択が別の道で変わったら自然に外れる）。
    pub multi: Vec<usize>,
    pub multi_for: Option<usize>,
    /// 拘束一覧で指している拘束が参照する図形と点（毎フレーム作り直す）。
    pub highlight: Vec<(usize, Option<String>)>,
    pub canvas: CanvasState,
    pub settings: Settings,
    pub json: JsonWindow,
    /// 貼り付けたレシピの取り込み（違いを見て選ぶ）。
    pub review: Option<Review>,
    /// SVG の読み込みで飛ばした・近似したもの（空なら窓を出さない）。
    pub import_notes: Vec<String>,
    pub status: Option<(bool, String, Instant)>,
    pub preview: panels::PreviewCache,
    autosave_due: Option<Instant>,
    /// 最後の自動保存のときの「未保存」の印（保存して印が消えたら自動保存し直す）。
    autosaved_dirty: bool,
    /// 未保存の変更があるまま閉じようとしたときの確認。
    close_dialog: bool,
    allow_close: bool,
    last_title: String,
    pub new_param_name: String,
    pub new_kind: String,
    /// 合成後の輪郭のキャッシュ（rev が変わったら作り直す）。
    outline_cache: Option<(u64, vmon_core::outline::Outline)>,
    pub new_mod_kind: String,
    pub new_constraint: vmon_core::recipe::Constraint,
    /// 開いているアイコンセット（なければ単体のレシピを編集）。
    pub set: Option<crate::setview::SetState>,
    /// 画素の揃いを調べる大きさ（0 ならキャンバスの大きさ）。
    pub pixel_size: u32,
    /// AI への修正依頼のウィンドウ（開いているか、依頼の文）。
    pub ai_window: (bool, String),
    /// 「文字をパスにする」のウィンドウ（開いているときだけ Some）。
    pub text_window: Option<TextWindow>,
    pub new_color_name: String,
}

impl VectorMonApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        setup_style(&cc.egui_ctx);
        let settings = Settings::load();
        let session = storage::load_session();
        let recipe = session
            .as_ref()
            .map(|s| s.recipe.clone())
            .unwrap_or_else(|| Recipe::from_json_str(SAMPLES[0].1).unwrap_or_default());
        let mut app = Self::with_state(settings, recipe);
        if let Some(p) = initial {
            app.open_path(p);
        } else if let Some(s) = session {
            app.restore_session(s);
        }
        app
    }

    /// 設定とレシピから作る（ファイルや自動保存は読まない。テストからも使う）。
    pub fn with_state(settings: Settings, recipe: Recipe) -> Self {
        let ev = evaluate(&recipe);
        Self {
            recipe,
            ev,
            rev: 1,
            history: History::default(),
            edit_key: None,
            path: None,
            dirty: false,
            selected: None,
            selected2: None,
            multi: Vec::new(),
            multi_for: None,
            highlight: Vec::new(),
            canvas: CanvasState::default(),
            settings,
            json: JsonWindow::default(),
            review: None,
            import_notes: Vec::new(),
            status: None,
            preview: panels::PreviewCache::default(),
            autosave_due: None,
            autosaved_dirty: false,
            close_dialog: false,
            allow_close: false,
            last_title: String::new(),
            new_param_name: String::new(),
            new_kind: "circle".into(),
            new_mod_kind: "subtract".into(),
            outline_cache: None,
            new_constraint: vmon_core::recipe::Constraint {
                kind: "horizontal".into(),
                enabled: true,
                ..Default::default()
            },
            set: None,
            pixel_size: 0,
            ai_window: (false, String::new()),
            text_window: None,
            new_color_name: String::new(),
        }
    }

    pub fn set_status(&mut self, ok: bool, msg: impl Into<String>) {
        self.status = Some((ok, msg.into(), Instant::now()));
    }

    fn reevaluate(&mut self) {
        self.ev = evaluate(&self.recipe);
        self.sync_set();
        self.rev += 1;
        if let Some(s) = self.selected
            && s >= self.recipe.entities.len()
        {
            self.selected = None;
            self.selected2 = None;
        }
    }

    /// レシピを変更する。`key` が同じ連続操作は 1 回の Undo にまとめる。
    pub fn edit(&mut self, key: Option<&str>, f: impl FnOnce(&mut Recipe)) -> bool {
        let before = self.recipe.clone();
        f(&mut self.recipe);
        if self.recipe == before {
            return false;
        }
        let same = key.is_some() && key.map(str::to_string) == self.edit_key;
        if !same {
            self.history.push(before);
        }
        self.edit_key = key.map(str::to_string);
        self.dirty = true;
        self.autosave_due = Some(Instant::now() + Duration::from_secs(2));
        self.reevaluate();
        true
    }

    /// 連続操作の区切り（マウスを離したとき）。
    pub fn end_edit_group(&mut self) {
        self.edit_key = None;
    }

    /// レシピを丸ごと置き換える（Undo 可能）。
    pub fn replace_recipe(&mut self, r: Recipe) {
        self.edit(None, |cur| *cur = r);
        self.selected = None;
        self.selected2 = None;
        self.canvas.drag = None;
    }

    pub fn undo(&mut self) {
        if let Some(prev) = self.history.undo.pop() {
            let cur = std::mem::replace(&mut self.recipe, prev);
            self.history.redo.push(cur);
            self.after_history();
        }
    }
    pub fn redo(&mut self) {
        if let Some(next) = self.history.redo.pop() {
            let cur = std::mem::replace(&mut self.recipe, next);
            self.history.undo.push(cur);
            self.after_history();
        }
    }
    fn after_history(&mut self) {
        self.edit_key = None;
        self.canvas.drag = None;
        self.dirty = true;
        self.autosave_due = Some(Instant::now() + Duration::from_secs(2));
        self.reevaluate();
    }

    pub fn solve_now(&mut self, pinned: &[(usize, String)]) {
        let mut r = self.recipe.clone();
        let rep = solve(&mut r, pinned);
        if rep.changed.is_empty() {
            self.set_status(rep.solved, rep.message);
            return;
        }
        let names: Vec<String> = rep
            .changed
            .iter()
            .take(4)
            .map(|(i, k, _, new)| {
                format!(
                    "{}.{k}={}",
                    self.recipe.entities[*i].id,
                    vmon_core::recipe::fmt_num(*new)
                )
            })
            .collect();
        self.edit(None, |cur| *cur = r);
        self.set_status(true, format!("{}: {}", rep.message, names.join(", ")));
    }

    // ---- ファイル ----

    /// 履歴を区切ってレシピを開く（ファイル・セットのアイコンを開いたとき）。
    pub fn load_recipe_fresh(&mut self, r: Recipe, path: Option<PathBuf>) {
        self.recipe = r;
        self.history = History::default();
        self.edit_key = None;
        self.selected = None;
        self.selected2 = None;
        self.canvas.drag = None;
        self.path = path;
        self.dirty = false;
        self.canvas.reset_view();
        self.reevaluate();
    }

    pub fn load_sample(&mut self, i: usize) {
        if !self.can_leave_set() {
            return;
        }
        self.set = None;
        match Recipe::from_json_str(SAMPLES[i].1) {
            Ok(r) => {
                self.replace_recipe(r);
                self.path = None;
                self.dirty = false;
                self.canvas.reset_view();
                self.set_status(true, format!("サンプル「{}」を開きました", SAMPLES[i].0));
            }
            Err(e) => self.set_status(false, e),
        }
    }

    /// SVG を読んで、保存していない新しいレシピにする（読めなかったものは「SVG の読み込み」の窓に出す）。
    pub fn import_svg(&mut self, p: PathBuf) {
        if !self.can_leave_set() {
            return;
        }
        let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| vmon_core::import::from_svg(&t, &name)) {
            Ok(im) => {
                self.set = None;
                let n = im.recipe.entities.len();
                self.replace_recipe(im.recipe);
                self.path = None;
                self.dirty = true;
                self.canvas.reset_view();
                let errs = self.ev.error_count();
                self.set_status(
                    errs == 0,
                    format!("{} から図形 {n} 個を読み込みました（未保存。注意 {} 件）", p.display(), im.notes.len()),
                );
                self.import_notes = im.notes;
            }
            Err(e) => self.set_status(false, format!("{} を読み込めません: {e}", p.display())),
        }
    }

    pub fn import_svg_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter("SVG", &["svg"]).pick_file() {
            self.import_svg(p);
        }
    }

    pub fn open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("レシピ JSON", &["json"])
            .add_filter("SVG（下書きとして読み込む）", &["svg"])
            .pick_file()
        {
            self.open_path(p);
        }
    }

    pub fn open_path(&mut self, p: PathBuf) {
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
            self.import_svg(p);
            return;
        }
        if std::fs::read_to_string(&p).is_ok_and(|t| t.contains("\"vector-mon/set\"")) {
            self.open_set(p);
            return;
        }
        if !self.can_leave_set() {
            return;
        }
        self.set = None;
        match std::fs::read_to_string(&p)
            .map_err(|e| e.to_string())
            .and_then(|t| Recipe::from_ai_text(&t))
        {
            Ok(r) => {
                let unknown = r.unknown_fields();
                self.replace_recipe(r);
                self.dirty = false;
                if unknown.is_empty() {
                    self.set_status(true, format!("{} を開きました", p.display()));
                } else {
                    self.set_status(true, format!("{} を開きました。このアプリの知らない項目（{}）は、保存してもそのまま残します", p.display(), unknown.join("、")));
                }
                self.settings.last_path = Some(p.clone());
                self.path = Some(p);
                self.canvas.reset_view();
            }
            Err(e) => self.set_status(false, format!("{} を開けません: {e}", p.display())),
        }
    }

    pub fn save(&mut self, save_as: bool) {
        if self.set.is_some() {
            if !save_as {
                self.save_set();
                return;
            }
            // セットの中で「名前を付けて保存」: セットの値を当てた単体のレシピとして書き出す（セットはそのまま）
            if let Some(p) = rfd::FileDialog::new().add_filter("レシピ JSON", &["json"]).set_file_name(format!("{}.json", file_stem(&self.recipe))).save_file() {
                match write_atomic(&p, self.recipe.to_json_pretty().as_bytes()) {
                    Ok(()) => self.set_status(true, format!("単体のレシピとして保存しました: {}", p.display())),
                    Err(e) => self.set_status(false, format!("保存できません: {e}")),
                }
            }
            return;
        }
        let path = match (&self.path, save_as) {
            (Some(p), false) => Some(p.clone()),
            _ => rfd::FileDialog::new()
                .add_filter("レシピ JSON", &["json"])
                .set_file_name(format!("{}.json", file_stem(&self.recipe)))
                .save_file(),
        };
        let Some(path) = path else { return };
        match write_atomic(&path, self.recipe.to_json_pretty().as_bytes()) {
            Ok(()) => {
                self.dirty = false;
                self.set_status(true, format!("{} に保存しました", path.display()));
                self.settings.last_path = Some(path.clone());
                self.path = Some(path);
            }
            Err(e) => self.set_status(false, format!("保存できません: {e}")),
        }
    }

    pub fn export_svg(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("SVG", &["svg"])
            .set_file_name(format!("{}.svg", file_stem(&self.recipe)))
            .save_file()
        {
            let svg = to_svg(&self.ev, &self.recipe.name);
            match write_atomic(&path, svg.as_bytes()) {
                Ok(()) => self.set_status(true, format!("SVG を書き出しました: {}", path.display())),
                Err(e) => self.set_status(false, format!("SVG を書き出せません: {e}")),
            }
        }
    }

    /// 合成後の輪郭（線を輪郭にし、切り抜きと合わせて 1 つにした形）。編集のたびに作り直す。
    pub fn outline(&mut self) -> &vmon_core::outline::Outline {
        if self.outline_cache.as_ref().map(|(r, _)| *r) != Some(self.rev) {
            let o = vmon_core::outline::outline(&self.ev, vmon_core::outline::DEFAULT_TOL);
            self.outline_cache = Some((self.rev, o));
        }
        &self.outline_cache.as_ref().unwrap().1
    }

    pub fn export_outline_svg(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("SVG", &["svg"])
            .set_file_name(format!("{}-outline.svg", file_stem(&self.recipe)))
            .save_file()
        {
            let svg = vmon_core::outline::to_outline_svg(&self.ev, &self.recipe.name, vmon_core::outline::DEFAULT_TOL);
            match write_atomic(&path, svg.as_bytes()) {
                Ok(()) => self.set_status(true, format!("輪郭 SVG（1 本のパス）を書き出しました: {}", path.display())),
                Err(e) => self.set_status(false, format!("輪郭 SVG を書き出せません: {e}")),
            }
        }
    }

    /// 合成した形（線の輪郭・切り抜き込み）をパスの図形にして足し、元の図形は隠す。選択があればその図形だけ。
    pub fn merge_to_path(&mut self) {
        let sel = self.selection();
        let only = (!sel.is_empty()).then_some(sel);
        let o = vmon_core::outline::outline_of(&self.ev, only.as_deref(), vmon_core::outline::DEFAULT_TOL);
        let id = self.recipe.fresh_id("merged");
        let Some(e) = vmon_core::outline::outline_to_path(&o, id.clone()) else {
            self.set_status(false, "合成する形がありません（描かれている図形がないか、線も塗りもありません）");
            return;
        };
        let targets: Vec<usize> = match only {
            Some(s) => s,
            None => self.recipe.entities.iter().enumerate().filter(|(_, e)| !e.construction && !e.hidden).map(|(i, _)| i).collect(),
        };
        let (subs, nodes) = (e.paths.as_ref().map_or(0, Vec::len), e.paths.iter().flatten().map(|s| s.nodes.len()).sum::<usize>());
        self.edit(None, |r| {
            for &i in &targets {
                r.entities[i].hidden = true;
            }
            r.entities.push(e);
        });
        self.set_selection(&[self.recipe.entities.len() - 1], None);
        let mut msg = format!(
            "合成した形をパス「{id}」にしました（部分 {subs}・節点 {nodes}。元の {} 個の図形は非表示にしました。曲線は折れ線になり、寸法の式はなくなります。Ctrl+Z で戻せます）",
            targets.len()
        );
        for n in &o.notes {
            msg.push_str(&format!(" / {n}"));
        }
        self.set_status(true, msg);
    }

    /// 合成した形を `d` だけ外へ（負なら内へ）広げた形を、パスの図形として足す（元の図形は残す）。選択があればその図形だけ。
    pub fn add_offset_path(&mut self, d: f64, round: bool) {
        let sel = self.selection();
        let only = (!sel.is_empty()).then_some(sel);
        let o = vmon_core::outline::outline_of(&self.ev, only.as_deref(), vmon_core::outline::DEFAULT_TOL);
        if o.shapes.is_empty() {
            self.set_status(false, "広げる形がありません（描かれている図形がないか、線も塗りもありません）");
            return;
        }
        let id = self.recipe.fresh_id(if d >= 0.0 { "grown" } else { "shrunk" });
        let Some(e) = vmon_core::outline::outline_to_path(&vmon_core::outline::offset_outline(&o, d, round), id.clone()) else {
            self.set_status(false, format!("内へ {} 縮めると形がなくなります", vmon_core::recipe::fmt_num(-d)));
            return;
        };
        self.edit(None, |r| r.entities.push(e));
        self.set_selection(&[self.recipe.entities.len() - 1], None);
        self.set_status(
            true,
            format!("{}形をパス「{id}」として足しました（元の図形はそのまま。曲線は折れ線になります）", if d >= 0.0 { format!("外へ {} 広げた", vmon_core::recipe::fmt_num(d)) } else { format!("内へ {} 縮めた", vmon_core::recipe::fmt_num(-d)) }),
        );
    }

    pub fn copy_outline_svg(&mut self, ctx: &egui::Context) {
        ctx.copy_text(vmon_core::outline::to_outline_svg(&self.ev, &self.recipe.name, vmon_core::outline::DEFAULT_TOL));
        self.set_status(true, "輪郭 SVG（1 本のパス）をクリップボードへコピーしました");
    }

    pub fn export_png(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PNG", &["png"])
            .set_file_name(format!("{}.png", file_stem(&self.recipe)))
            .save_file()
        {
            let fg = if self.settings.dark_canvas { FG_ON_DARK } else { FG_ON_LIGHT };
            let opts = RenderOptions::from_eval(&self.ev, fg);
            match png_bytes(&self.ev, self.settings.png_size, &opts)
                .and_then(|b| write_atomic(&path, &b).map_err(|e| e.to_string()))
            {
                Ok(()) => self.set_status(
                    true,
                    format!("PNG（{} px）を書き出しました: {}", self.settings.png_size, path.display()),
                ),
                Err(e) => self.set_status(false, format!("PNG を書き出せません: {e}")),
            }
        }
    }

    pub fn copy_svg(&mut self, ctx: &egui::Context) {
        ctx.copy_text(to_svg(&self.ev, &self.recipe.name));
        self.set_status(true, "SVG をクリップボードへコピーしました");
    }

    pub fn copy_json(&mut self, ctx: &egui::Context) {
        ctx.copy_text(self.recipe.to_json_pretty());
        self.set_status(true, "レシピ JSON をクリップボードへコピーしました");
    }

    pub fn copy_guide(&mut self, ctx: &egui::Context) {
        ctx.copy_text(GUIDE.to_string());
        self.set_status(true, "チャット AI 向けの説明書をコピーしました。チャットに貼り付けて使います");
    }

    pub fn paste_recipe(&mut self) {
        let text = arboard::Clipboard::new().and_then(|mut c| c.get_text());
        match text {
            Ok(t) => {
                self.review_text(&t);
            }
            Err(e) => self.set_status(false, format!("クリップボードを読めません: {e}")),
        }
    }

    /// テキスト（AI の返答など）からレシピを読み、今のレシピとの違いを「取り込み」の窓で見せる。
    /// 今のレシピに図形がなければ、そのまま置き換える。
    pub fn review_text(&mut self, text: &str) -> bool {
        match Recipe::from_ai_text(text) {
            Ok(r) => {
                if self.recipe.entities.is_empty() {
                    return self.apply_text(text);
                }
                let changes = vmon_core::merge::diff(&self.recipe, &r);
                if changes.is_empty() {
                    self.set_status(true, "今のレシピと違いはありません");
                } else {
                    let n = changes.len();
                    self.review = Some(Review { accept: vec![true; n], changes, new: r });
                    self.set_status(true, format!("違いが {n} か所あります。取り込む変更を選んでください"));
                }
                true
            }
            Err(e) => {
                self.set_status(false, e);
                false
            }
        }
    }

    /// テキスト（AI の返答など）からレシピを読み込んで置き換える。
    pub fn apply_text(&mut self, text: &str) -> bool {
        match Recipe::from_ai_text(text) {
            Ok(r) => {
                self.replace_recipe(r);
                let errs = self.ev.error_count();
                if errs > 0 {
                    self.set_status(false, format!("レシピを読み込みました（エラー {errs} 件。左下の診断を確認してください）"));
                } else {
                    self.set_status(true, "レシピを読み込みました");
                }
                self.canvas.reset_view();
                true
            }
            Err(e) => {
                self.set_status(false, e);
                false
            }
        }
    }

    fn flush_autosave(&mut self, force: bool) {
        if let Some(t) = self.autosave_due
            && (force || Instant::now() >= t)
        {
            storage::save_session(&self.session());
            self.autosave_due = None;
            self.autosaved_dirty = self.dirty;
        }
    }

    /// 今の状態を自動保存の形にする。
    pub fn session(&self) -> storage::Session {
        storage::Session {
            path: self.path.clone(),
            dirty: self.dirty,
            recipe: self.recipe.clone(),
            set: self.set.as_ref().map(|st| storage::SetSession {
                path: st.path.clone(),
                set: st.set_dirty.then(|| st.set.clone()),
                icons: st
                    .icons
                    .iter()
                    .zip(&st.icon_dirty)
                    .filter(|(_, d)| **d)
                    .filter_map(|(i, _)| i.recipe.clone().ok().map(|r| (i.path.clone(), r)))
                    .collect(),
                current: st.current,
            }),
        }
    }

    /// 未保存の変更があるか（開いているレシピか、セットのどこか）。
    pub fn has_unsaved(&self) -> bool {
        self.dirty || self.set.as_ref().is_some_and(crate::setview::SetState::any_dirty)
    }

    /// 前回の自動保存から戻す。未保存の変更がなければファイルから開き直す。
    fn restore_session(&mut self, s: storage::Session) {
        let unsaved = s.has_unsaved();
        if let Some(ss) = s.set {
            self.restore_set_session(ss);
            if self.set.is_some() {
                return;
            }
        } else if !unsaved && let Some(p) = &s.path && p.exists() {
            self.open_path(p.clone());
            return;
        }
        // 単体のレシピ（またはセットが開けなかったとき）: 自動保存の中身をそのファイルのものとして戻す
        self.path = s.path;
        self.dirty = s.dirty;
        if s.dirty {
            self.set_status(true, "前回の保存していない変更を戻しました（保存するまでファイルは前のままです）");
        }
    }

    /// 閉じる前の確認の窓。
    fn close_window(&mut self, ctx: &egui::Context) {
        if !self.close_dialog {
            return;
        }
        let mut close = false;
        let mut cancel = false;
        egui::Window::new("保存していない変更があります")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let what = match &self.set {
                    Some(st) => {
                        let n = st.icon_dirty.iter().filter(|d| **d).count();
                        let mut parts = Vec::new();
                        if n > 0 {
                            parts.push(format!("アイコン {n} 個"));
                        }
                        if st.set_dirty {
                            parts.push("セットの共通の値".to_string());
                        }
                        format!("セットの{}に、保存していない変更があります。", parts.join("と"))
                    }
                    None => "開いているレシピに、保存していない変更があります。".into(),
                };
                ui.label(what);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("保存して閉じる").clicked() {
                        self.save(false);
                        close = !self.has_unsaved();
                        if !close {
                            cancel = true;
                        }
                    }
                    if ui.button("保存せずに閉じる").on_hover_text("変更は捨てます（次に開くときはファイルの内容になります）").clicked() {
                        close = true;
                        // 捨てた変更を次の起動で戻さないよう、「ファイルを開き直す」だけの自動保存にする
                        let mut s = self.session();
                        s.dirty = false;
                        if let Some(ss) = &mut s.set {
                            ss.set = None;
                            ss.icons.clear();
                        }
                        storage::save_session(&s);
                        self.autosave_due = None;
                    }
                    if ui.button("やめる").clicked() {
                        cancel = true;
                    }
                });
            });
        if close {
            self.close_dialog = false;
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if cancel {
            self.close_dialog = false;
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        let (undo, redo, save, open, del, esc) = ctx.input_mut(|i| {
            let cmd = egui::Modifiers::COMMAND;
            let cmd_shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
            (
                !typing && i.consume_key(cmd, egui::Key::Z),
                !typing
                    && (i.consume_key(cmd, egui::Key::Y) || i.consume_key(cmd_shift, egui::Key::Z)),
                i.consume_key(cmd, egui::Key::S),
                i.consume_key(cmd, egui::Key::O),
                !typing && i.key_pressed(egui::Key::Delete),
                !typing && i.key_pressed(egui::Key::Escape),
            )
        });
        if undo {
            self.undo();
        }
        if redo {
            self.redo();
        }
        if save {
            self.save(false);
        }
        if open {
            self.open_dialog();
        }
        if del && let Some((i, s, n)) = self.node_selected() {
            // パスの節点を選んでいるときは、その節点だけを消す
            let mut res = Ok(());
            self.edit(None, |r| res = vmon_core::edit::delete_path_node(r, i, s, n));
            match res {
                Ok(()) => self.set_status(true, "節点を消しました"),
                Err(m) => self.set_status(false, m),
            }
            self.canvas.node_sel = None;
        } else if del {
            let sel = self.selection();
            if sel.len() > 1 {
                self.delete_entities(&sel);
            } else if let Some(i) = self.selected {
                self.delete_entity(i);
            }
        }
        // 図形のコピー・切り取り・貼り付け（文字の入力中は欄のほうに任せる）
        if !typing {
            let (copy, cut, paste) = ctx.input(|i| {
                let mut paste = None;
                let (mut copy, mut cut) = (false, false);
                for e in &i.events {
                    match e {
                        egui::Event::Copy => copy = true,
                        egui::Event::Cut => cut = true,
                        egui::Event::Paste(s) => paste = Some(s.clone()),
                        _ => {}
                    }
                }
                (copy, cut, paste)
            });
            if copy || cut {
                self.copy_selected(ctx, cut);
            }
            if let Some(text) = paste {
                self.paste_text(&text);
            }
        }
        // 作図ツール・複製・矢印キー移動
        if !typing {
            // 矢印キーはスナップの刻みずつ（スナップなしなら 0.5）、Shift で 2 倍
            let unit = if self.settings.snap > 0.0 { self.settings.snap } else { 0.5 };
            let (tool, dup, nudge) = ctx.input_mut(|i| {
                use crate::canvas::Tool;
                let none = egui::Modifiers::NONE;
                let tool = [(egui::Key::V, Tool::Select), (egui::Key::L, Tool::Line), (egui::Key::R, Tool::Rect), (egui::Key::C, Tool::Circle), (egui::Key::E, Tool::Ellipse), (egui::Key::G, Tool::Polygon), (egui::Key::S, Tool::Star), (egui::Key::P, Tool::Polyline), (egui::Key::A, Tool::Arc3), (egui::Key::B, Tool::Curve), (egui::Key::N, Tool::Pen)]
                    .into_iter()
                    .find(|(k, _)| i.consume_key(none, *k))
                    .map(|(_, t)| t);
                let dup = i.consume_key(egui::Modifiers::COMMAND, egui::Key::D);
                let step = if i.modifiers.shift { unit * 2.0 } else { unit };
                let mut d = (0.0, 0.0);
                for (k, dx, dy) in [
                    (egui::Key::ArrowLeft, -1.0, 0.0),
                    (egui::Key::ArrowRight, 1.0, 0.0),
                    (egui::Key::ArrowUp, 0.0, -1.0),
                    (egui::Key::ArrowDown, 0.0, 1.0),
                ] {
                    if i.key_pressed(k) {
                        d = (d.0 + dx * step, d.1 + dy * step);
                    }
                }
                (tool, dup, d)
            });
            if let Some(t) = tool {
                self.canvas.tool = t;
                self.canvas.cancel_drawing();
            }
            if matches!(self.canvas.tool, crate::canvas::Tool::Polyline | crate::canvas::Tool::Curve)
                && !self.canvas.clicks.is_empty()
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
            {
                crate::canvas::finish_click_tool(self);
            }
            if self.canvas.tool == crate::canvas::Tool::Pen
                && !self.canvas.pen.is_empty()
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
            {
                crate::canvas::finish_pen(self, false);
            }
            if dup {
                self.duplicate_selected();
            }
            if nudge != (0.0, 0.0) && self.selected.is_some() {
                let ev = self.ev.clone();
                let sel = self.selection();
                let mut res = vmon_core::edit::DragResult::default();
                self.edit(Some("nudge"), |r| {
                    for &i in &sel {
                        let one = vmon_core::edit::move_entity(r, &ev, i, vmon_core::geom::p(nudge.0, nudge.1), None);
                        res.blocked.extend(one.blocked);
                    }
                });
                res.blocked.dedup();
                if !res.blocked.is_empty() {
                    self.set_status(false, format!("式で決まる軸は動かしません: {}", res.blocked.join(", ")));
                }
            }
        }
        if esc {
            self.canvas.tool = crate::canvas::Tool::Select;
            self.canvas.drag = None;
            self.selected = None;
            self.selected2 = None;
            self.canvas.cancel_drawing();
        }
    }

    /// 選んでいるパスの節点（図形, 部分パス, 節点）。選んでいる図形のもので、まだあるときだけ。
    pub fn node_selected(&self) -> Option<(usize, usize, usize)> {
        let (i, s, n) = self.canvas.node_sel?;
        let e = self.recipe.entities.get(i)?;
        (self.selected == Some(i) && e.kind == "path" && e.paths.as_ref()?.get(s)?.nodes.len() > n).then_some((i, s, n))
    }

    /// 選んでいる図形すべて（いま選んでいる図形が先頭、残りは番号順）。
    pub fn selection(&self) -> Vec<usize> {
        let Some(s) = self.selected else { return Vec::new() };
        let mut v = vec![s];
        if self.multi_for == Some(s) {
            let n = self.recipe.entities.len();
            let mut rest: Vec<usize> = self.multi.iter().copied().filter(|&i| i != s && i < n).collect();
            rest.sort_unstable();
            rest.dedup();
            v.extend(rest);
        }
        v
    }

    /// 選択をまとめて決める（`primary` がインスペクタに出る図形。None なら `v` の先頭）。
    pub fn set_selection(&mut self, v: &[usize], primary: Option<usize>) {
        let p = primary.filter(|p| v.contains(p)).or_else(|| v.first().copied());
        self.selected = p;
        self.multi = v.iter().copied().filter(|i| Some(*i) != p).collect();
        self.multi_for = p;
    }

    /// 図形を選択に足す・選択から外す（Shift+クリック）。
    pub fn toggle_selected(&mut self, i: usize) {
        let mut v = self.selection();
        if let Some(k) = v.iter().position(|&j| j == i) {
            v.remove(k);
            let primary = if self.selected == Some(i) { None } else { self.selected };
            self.set_selection(&v, primary);
        } else {
            v.push(i);
            let primary = self.selected.or(Some(i));
            self.set_selection(&v, primary);
        }
    }

    pub fn duplicate_selected(&mut self) {
        let sel = self.selection();
        if sel.len() > 1 {
            let mut news = Vec::new();
            self.edit(None, |r| news = vmon_core::edit::duplicate_entities(r, &sel, 1.0));
            self.set_selection(&news, None);
            self.set_status(true, format!("{} 個の図形を複製しました（数値の位置は 1 ずらし、式はそのまま）", news.len()));
            return;
        }
        let Some(i) = self.selected else { return };
        let mut j = i;
        self.edit(None, |r| j = vmon_core::edit::duplicate_entity(r, i, 1.0));
        self.selected = Some(j);
        let id = self.recipe.entities[j].id.clone();
        self.set_status(true, format!("「{id}」として複製しました（数値の位置は 1 ずらし、式はそのまま）"));
    }

    /// 選んでいる図形をクリップボードへ（使っているパラメータも一緒に）。`cut` なら削除もする。
    pub fn copy_selected(&mut self, ctx: &egui::Context, cut: bool) {
        let sel = self.selection();
        if sel.is_empty() {
            return;
        }
        ctx.copy_text(vmon_core::clip::copy_entities(&self.recipe, &sel));
        if cut {
            self.delete_entities(&sel);
            self.set_status(true, format!("{} 個の図形を切り取りました（Ctrl+V で貼り付け）", sel.len()));
        } else {
            self.set_status(true, format!("{} 個の図形をコピーしました（Ctrl+V で貼り付け。ほかのアイコンにも貼れます）", sel.len()));
        }
    }

    /// クリップボードの図形を貼り付ける（id が重なれば付け直し、位置を 1 ずらす）。
    pub fn paste_text(&mut self, text: &str) {
        let mut probe = self.recipe.clone();
        match vmon_core::clip::paste_entities(&mut probe, text, 1.0) {
            Ok(r) => {
                self.edit(None, |cur| *cur = probe);
                self.set_selection(&r.added, None);
                let mut msg = format!("{} 個の図形を貼り付けました", r.added.len());
                if r.renamed > 0 {
                    msg.push_str(&format!("（id が重なった {} 個は付け直し、位置を 1 ずらしました）", r.renamed));
                }
                if !r.new_params.is_empty() {
                    msg.push_str(&format!(" / パラメータを足しました: {}", r.new_params.iter().map(|n| format!("${n}")).collect::<Vec<_>>().join(", ")));
                }
                if !r.kept_params.is_empty() {
                    msg.push_str(&format!(" / 同じ名前のパラメータはこのレシピの値を使います: {}", r.kept_params.iter().map(|n| format!("${n}")).collect::<Vec<_>>().join(", ")));
                }
                self.set_status(true, msg);
            }
            Err(e) => self.set_status(false, e),
        }
    }

    /// 選んだ図形をまとめて削除する。
    pub fn delete_entities(&mut self, sel: &[usize]) {
        self.selected2 = None;
        let mut v = sel.to_vec();
        v.sort_unstable();
        v.dedup();
        let refs: usize = v.iter().map(|&i| self.recipe.reference_count(&self.recipe.entities[i].id)).sum();
        self.edit(None, |r| {
            for &i in v.iter().rev() {
                r.entities.remove(i);
            }
        });
        self.set_selection(&[], None);
        let n = v.len();
        if refs > 0 {
            self.set_status(false, format!("{n} 個の図形を削除しました。参照していた {refs} か所はエラー・未評価になります（元に戻すで復元できます）"));
        } else {
            self.set_status(true, format!("{n} 個の図形を削除しました"));
        }
    }

    pub fn delete_entity(&mut self, i: usize) {
        self.selected2 = None;
        let id = self.recipe.entities[i].id.clone();
        let refs = self.recipe.reference_count(&id);
        self.edit(None, |r| {
            r.entities.remove(i);
        });
        self.selected = None;
        if refs > 0 {
            self.set_status(
                false,
                format!("図形「{id}」を削除しました。参照していた {refs} か所はエラー・未評価になります（元に戻すで復元できます）"),
            );
        } else {
            self.set_status(true, format!("図形「{id}」を削除しました"));
        }
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("ファイル", |ui| {
                ui.menu_button("サンプルを開く", |ui| {
                    for (i, (name, _)) in SAMPLES.iter().enumerate() {
                        if ui.button(*name).clicked() {
                            ui.close();
                            self.load_sample(i);
                        }
                    }
                });
                if ui.button("新規（空のレシピ）").clicked() {
                    ui.close();
                    if !self.can_leave_set() {
                        return;
                    }
                    self.set = None;
                    self.replace_recipe(Recipe::default());
                    self.path = None;
                    self.dirty = false;
                }
                ui.separator();
                if ui.button("開く...  Ctrl+O").clicked() {
                    ui.close();
                    self.open_dialog();
                }
                if ui.button("SVG を読み込む...").on_hover_text("SVG の図形（線・矩形・円・楕円・折れ線・path）からレシピの下書きを作ります。寸法は数のまま入るので、変数や拘束はあとから付けます").clicked() {
                    ui.close();
                    self.import_svg_dialog();
                }
                if ui.button("保存  Ctrl+S").clicked() {
                    ui.close();
                    self.save(false);
                }
                if ui.button("名前を付けて保存...").clicked() {
                    ui.close();
                    self.save(true);
                }
                ui.separator();
                if ui.button("セットを開く...").clicked() {
                    ui.close();
                    if let Some(p) = rfd::FileDialog::new().add_filter("セット JSON", &["json"]).pick_file() {
                        self.open_set(p);
                    }
                }
                if ui.add_enabled(self.set.is_some(), egui::Button::new("セットを閉じる")).clicked() {
                    ui.close();
                    self.close_set();
                }
                ui.separator();
                if ui.button("SVG を書き出す...").clicked() {
                    ui.close();
                    self.export_svg();
                }
                if ui.button("PNG を書き出す...").clicked() {
                    ui.close();
                    self.export_png();
                }
            });
            ui.menu_button("編集", |ui| {
                if ui.add_enabled(self.history.can_undo(), egui::Button::new("元に戻す  Ctrl+Z")).clicked() {
                    ui.close();
                    self.undo();
                }
                if ui.add_enabled(self.history.can_redo(), egui::Button::new("やり直す  Ctrl+Y")).clicked() {
                    ui.close();
                    self.redo();
                }
                ui.separator();
                if ui.button("レシピ JSON を編集...").clicked() {
                    ui.close();
                    self.open_json_window();
                }
                if ui.button("レシピ JSON をコピー").clicked() {
                    ui.close();
                    self.copy_json(ctx);
                }
                if ui.button("クリップボードのレシピを貼り付け（違いを見て取り込む）").clicked() {
                    ui.close();
                    self.paste_recipe();
                }
                ui.separator();
                if ui.button("文字をパスにする...").on_hover_text("フォントを選んで、文字の形をパスの図形（塗り）として足します（あとから打ち直すことはできません）").clicked() {
                    ui.close();
                    self.text_window = Some(TextWindow { text: "Aa".into(), size: (self.ev.height * 0.5).max(1.0), x: self.ev.width * 0.1, y: self.ev.height * 0.7 });
                }
                ui.separator();
                if ui.button("拘束を解く").clicked() {
                    ui.close();
                    self.solve_now(&[]);
                }
            });
            ui.menu_button("表示", |ui| {
                ui.checkbox(&mut self.settings.show_grid, "グリッド");
                ui.checkbox(&mut self.settings.show_construction, "作図補助線");
                ui.checkbox(&mut self.settings.show_outline, "合成後の輪郭（輪郭 SVG の形）");
                ui.checkbox(&mut self.settings.dark_canvas, "暗い背景で編集");
                if ui.button("表示をリセット").clicked() {
                    ui.close();
                    self.canvas.reset_view();
                }
            });
            ui.menu_button("AI", |ui| {
                if ui.button("チャット AI 向けの説明書をコピー").clicked() {
                    ui.close();
                    self.copy_guide(ctx);
                }
                if ui.button("修正依頼文を作る（問題＋レシピ）...").clicked() {
                    ui.close();
                    self.ai_window.0 = true;
                }
                if ui.button("今のレシピをコピー（修正依頼用）").clicked() {
                    ui.close();
                    self.copy_json(ctx);
                }
                if ui.button("AI の返答を貼り付けて取り込む...").on_hover_text("クリップボードの返答（説明文やコードブロックが混ざっていても可）を読み、今のレシピとの違いを見て選んで取り込みます").clicked() {
                    ui.close();
                    self.paste_recipe();
                }
            });

            ui.separator();
            if ui.add_enabled(self.history.can_undo(), egui::Button::new("↶")).on_hover_text("元に戻す").clicked() {
                self.undo();
            }
            if ui.add_enabled(self.history.can_redo(), egui::Button::new("↷")).on_hover_text("やり直す").clicked() {
                self.redo();
            }
            ui.separator();
            ui.label("スナップ");
            egui::ComboBox::from_id_salt("snap")
                .width(60.0)
                .selected_text(snap_label(self.settings.snap))
                .show_ui(ui, |ui| {
                    for s in SNAP_STEPS {
                        ui.selectable_value(&mut self.settings.snap, *s, snap_label(*s));
                    }
                });
            ui.checkbox(&mut self.settings.object_snap, "点に吸着")
                .on_hover_text("ドラッグ・作図で、ほかの図形の端・角・中心・頂点に吸い付きます（Alt を押している間は吸着もグリッドも切れます）");
            ui.add_enabled(self.settings.object_snap, egui::Checkbox::new(&mut self.settings.curve_snap, "線・交点にも"))
                .on_hover_text("点がないところでは、2 つの図形の交点（×）と、線の上のいちばん近い位置（◇）にも吸い付きます");
            ui.checkbox(&mut self.settings.auto_solve, "ドラッグ後に拘束を解く");
            ui.separator();
            if ui.button("JSON").on_hover_text("レシピ JSON を表示・編集").clicked() {
                self.open_json_window();
            }
            if ui.button("SVG をコピー").clicked() {
                self.copy_svg(ctx);
            }
        });
    }

    pub fn open_json_window(&mut self) {
        self.json.open = true;
        self.json.text = self.recipe.to_json_pretty();
        self.json.message = None;
    }

    fn json_window(&mut self, ctx: &egui::Context) {
        if !self.json.open {
            return;
        }
        let mut open = true;
        let mut apply = false;
        let mut reload = false;
        let mut paste = false;
        egui::Window::new("レシピ JSON")
            .open(&mut open)
            .default_size([520.0, 560.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.label("レシピが正本です。ここで直して「適用」すると図形が作り直されます（元に戻すで取り消せます）。");
                ui.label("チャット AI の返答をそのまま貼り付けても読み込めます（説明文やコードブロックが混ざっていても可）。");
                ui.horizontal(|ui| {
                    if ui.button(RichText::new("適用").strong()).clicked() {
                        apply = true;
                    }
                    if ui.button("今のレシピを表示").clicked() {
                        reload = true;
                    }
                    if ui.button("クリップボードから貼り付け（違いを見て取り込む）").clicked() {
                        paste = true;
                    }
                    if ui.button("コピー").clicked() {
                        ctx.copy_text(self.json.text.clone());
                    }
                });
                if let Some((ok, m)) = &self.json.message {
                    ui.colored_label(if *ok { COLOR_OK } else { COLOR_BAD }, m);
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.json.text)
                            .code_editor()
                            .desired_width(f32::INFINITY)
                            .desired_rows(30),
                    );
                });
            });
        self.json.open = open;
        if reload {
            self.json.text = self.recipe.to_json_pretty();
            self.json.message = None;
        }
        if paste {
            match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                Ok(t) => {
                    if self.review_text(&t) && self.review.is_some() {
                        self.json.message = Some((true, "違いを「AI の返答を取り込む」の窓に出しました".into()));
                    } else if self.review.is_none() {
                        self.json.text = self.recipe.to_json_pretty();
                    }
                }
                Err(e) => self.json.message = Some((false, format!("クリップボードを読めません: {e}"))),
            }
        }
        if apply {
            let text = self.json.text.clone();
            if self.apply_text(&text) {
                self.json.text = self.recipe.to_json_pretty();
                let errs = self.ev.error_count();
                self.json.message = Some((
                    errs == 0,
                    if errs == 0 { "適用しました".into() } else { format!("適用しました（エラー {errs} 件）") },
                ));
            } else if let Some((_, m, _)) = &self.status {
                self.json.message = Some((false, m.clone()));
            }
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| if self.recipe.name.is_empty() { "無題".into() } else { self.recipe.name.clone() });
        let name = match &self.set {
            Some(s) => format!("{} / {name}", if s.set.name.is_empty() { "セット" } else { &s.set.name }),
            None => name,
        };
        let title = format!("{APP_TITLE} - {name}{}", if self.dirty { " *" } else { "" });
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }
}

fn snap_label(s: f64) -> String {
    if s <= 0.0 { "なし".into() } else { vmon_core::recipe::fmt_num(s) }
}

fn file_stem(r: &Recipe) -> String {
    let s: String = r
        .name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if s.is_empty() { "icon".into() } else { s }
}

impl eframe::App for VectorMonApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.highlight.clear();
        if ctx.input(|i| i.viewport().close_requested()) {
            if !self.allow_close && self.has_unsaved() {
                // 黙って閉じると、セットのほかのアイコンの変更などが失われる。確かめてから閉じる
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.close_dialog = true;
            }
            if !self.allow_close {
                self.autosave_due = Some(Instant::now());
                self.flush_autosave(true);
            }
            self.settings.save();
        }
        self.shortcuts(&ctx);
        if self.dirty != self.autosaved_dirty && self.autosave_due.is_none() {
            // 保存して印が消えたとき（など）も自動保存を今の状態にそろえる
            self.autosave_due = Some(Instant::now());
        }
        self.flush_autosave(false);
        self.close_window(&ctx);
        self.update_title(&ctx);
        // ドラッグ中・ホイールを回している間（0.6 秒）は 1 回の Undo にまとめる
        let wheeling = crate::widgets::last_wheel_edit(&ctx).is_some_and(|t| t.elapsed() < Duration::from_millis(600));
        if !ctx.input(|i| i.pointer.any_down()) && !wheeling {
            self.end_edit_group();
        }

        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui, &ctx));
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(w) = self.canvas.hover_world {
                    ui.monospace(format!("x {:>6.2}  y {:>6.2}", w.x, w.y));
                    ui.separator();
                }
                // 知らせは 12 秒だけ出し、そのあとは操作のヒントに戻す
                if let Some((ok, msg, at)) = &self.status
                    && at.elapsed() < Duration::from_secs(12)
                {
                    ui.colored_label(if *ok { COLOR_OK } else { COLOR_BAD }, msg);
                } else {
                    ui.label("ホイール: ズーム / 中ボタン・Space+ドラッグ: パン / Alt: スナップ・吸着なし / Ctrl+ドラッグ: 縦横・45° に固定 / 緑の輪: ほかの図形の点に吸着 / 橙の点は式で決まる軸（動かない） / Shift+ドラッグ: 式のパラメータを調整");
                }
            });
        });
        if self.set.is_some() {
            egui::Panel::bottom("set").show(ui, |ui| crate::setview::set_bar(self, ui, &ctx));
        }
        egui::Panel::left("left").default_size(300.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| panels::left_panel(self, ui, &ctx));
        });
        egui::Panel::right("right").default_size(320.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| panels::right_panel(self, ui, &ctx));
        });
        egui::Panel::top("tools").show(ui, |ui| {
            ui.horizontal(|ui| {
                for (tool, label, key) in crate::canvas::Tool::ALL {
                    let r = ui.selectable_label(self.canvas.tool == tool, format!("{label} ({key})"));
                    if r.clicked() {
                        self.canvas.tool = tool;
                        self.canvas.cancel_drawing();
                    }
                }
                ui.separator();
                ui.checkbox(&mut self.canvas.param_lock, "パラメータ調整")
                    .on_hover_text("オンにすると、ドラッグで式の元のパラメータを動かします（Shift+ドラッグと同じ）");
                ui.separator();
                let sel = self.selected.is_some();
                if ui.add_enabled(sel, egui::Button::new("複製 (Ctrl+D)")).clicked() {
                    self.duplicate_selected();
                }
                ui.label(
                    egui::RichText::new("作図: ドラッグで大きさを決めます（0.5 スナップ）。矢印キー: 選択図形を移動（Shift で 1）")
                        .color(crate::widgets::COLOR_DIM)
                        .small(),
                );
            });
        });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(egui::Color32::from_rgb(40, 44, 54)))
            .show(ui, |ui| show_canvas(self, ui));
        self.json_window(&ctx);
        self.review_window(&ctx);
        self.import_notes_window(&ctx);
        self.ai_request_window(&ctx);
        self.text_path_window(&ctx);
    }
}

impl VectorMonApp {
    /// 「文字をパスにする」のウィンドウ: 文字・フォント・大きさ・位置を決めて、パスとして足す。
    fn text_path_window(&mut self, ctx: &egui::Context) {
        let Some(mut w) = self.text_window.take() else { return };
        let mut open = true;
        let mut add = false;
        egui::Window::new("文字をパスにする").open(&mut open).default_width(420.0).show(ctx, |ui| {
            ui.label("文字（改行で次の行）");
            ui.add(egui::TextEdit::multiline(&mut w.text).desired_rows(2).desired_width(f32::INFINITY));
            ui.horizontal(|ui| {
                ui.label("フォント");
                let name = self.settings.text_font.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
                ui.label(egui::RichText::new(name.unwrap_or_else(|| "（まだ選んでいません）".into())).strong());
                if ui.button("選ぶ...").clicked() {
                    let mut d = rfd::FileDialog::new().add_filter("フォント", &["ttf", "otf", "ttc", "otc"]);
                    d = match self.settings.text_font.as_ref().and_then(|p| p.parent()) {
                        Some(dir) => d.set_directory(dir),
                        None if cfg!(windows) => d.set_directory("C:\\Windows\\Fonts"),
                        None => d,
                    };
                    if let Some(p) = d.pick_file() {
                        self.settings.text_font = Some(p);
                    }
                }
            });
            egui::Grid::new("text_path_grid").num_columns(2).show(ui, |ui| {
                ui.label("大きさ（1 em）");
                ui.add(egui::DragValue::new(&mut w.size).speed(0.1).range(0.1..=1000.0));
                ui.end_row();
                ui.label("左端 x");
                ui.add(egui::DragValue::new(&mut w.x).speed(0.1));
                ui.end_row();
                ui.label("ベースライン y");
                ui.add(egui::DragValue::new(&mut w.y).speed(0.1));
                ui.end_row();
            });
            ui.label(
                egui::RichText::new("文字の形を節点と曲線のパスにします（文字としては残りません）。字詰め・合字は使いません。フォントを輪郭にして配ってよいかは、フォントごとの使用条件を確かめてください。")
                    .color(COLOR_DIM)
                    .small(),
            );
            if ui.add_enabled(self.settings.text_font.is_some(), egui::Button::new("パスにして足す")).clicked() {
                add = true;
            }
        });
        if add {
            match self.settings.text_font.clone().map(std::fs::read) {
                Some(Ok(data)) => self.add_text_path(&data, &w.text, w.size, w.x, w.y),
                Some(Err(e)) => self.set_status(false, format!("フォントを読めません: {e}")),
                None => {}
            }
        }
        if open {
            self.text_window = Some(w);
        }
    }

    /// 文字をパスにして足し、選ぶ。
    pub fn add_text_path(&mut self, font: &[u8], text: &str, size: f64, x: f64, y: f64) {
        let id = self.recipe.fresh_id("text");
        match vmon_core::text::text_to_path(font, text, x, y, size, id.clone()) {
            Ok(t) => {
                let n = t.entity.paths.as_ref().map_or(0, Vec::len);
                self.edit(None, |r| r.entities.push(t.entity));
                self.set_selection(&[self.recipe.entities.len() - 1], None);
                let mut msg = format!("文字をパス「{id}」にしました（部分 {n}）");
                if !t.missing.is_empty() {
                    msg.push_str(&format!("。このフォントにない文字は飛ばしました: {}", t.missing.iter().collect::<String>()));
                }
                self.set_status(t.missing.is_empty(), msg);
            }
            Err(m) => self.set_status(false, m),
        }
    }

    /// AI への修正依頼文を作るウィンドウ。アプリが見つけた問題と今のレシピに、人の依頼を添える。
    fn ai_request_window(&mut self, ctx: &egui::Context) {
        if !self.ai_window.0 {
            return;
        }
        let mut open = true;
        let mut copy = false;
        let text = vmon_core::ai::fix_request(&self.recipe, &self.ev, &self.ai_window.1);
        egui::Window::new("AI に修正を頼む").open(&mut open).default_width(520.0).show(ctx, |ui| {
            ui.label("依頼（任意）: 例「タブをもう少し広く」「線を細めに」");
            ui.add(egui::TextEdit::multiline(&mut self.ai_window.1).desired_rows(3).desired_width(f32::INFINITY));
            ui.separator();
            match &text {
                Some(t) => {
                    let n = t.lines().filter(|l| l.starts_with("- [")).count();
                    ui.label(if n > 0 { format!("アプリが見つけた問題 {n} 件と今のレシピを添えます") } else { "問題は見つかっていません。依頼と今のレシピを添えます".into() });
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(t.as_str()).monospace().small()).wrap());
                    });
                    if ui.button("依頼文をコピー").clicked() {
                        copy = true;
                    }
                    ui.label(
                        egui::RichText::new("チャット AI に貼り付け、返ってきた答えは「AI → AI の返答を貼り付けて取り込む」で、違いを見ながら取り込めます")
                            .color(crate::widgets::COLOR_DIM)
                            .small(),
                    );
                }
                None => {
                    ui.colored_label(crate::widgets::COLOR_OK, "✔ エラー・満たしていない拘束・にじむ辺はありません。依頼を書くと依頼文を作れます");
                }
            }
        });
        if copy && let Some(t) = text {
            ctx.copy_text(t);
            self.set_status(true, "修正依頼文をコピーしました。チャット AI に貼り付けてください");
        }
        self.ai_window.0 = open;
    }
}

/// 貼り付けたレシピの取り込み待ち。
pub struct Review {
    pub new: Recipe,
    pub changes: Vec<vmon_core::merge::Change>,
    pub accept: Vec<bool>,
}

impl VectorMonApp {
    fn review_window(&mut self, ctx: &egui::Context) {
        let Some(rv) = self.review.as_mut() else { return };
        let mut open = true;
        let mut action: Option<&str> = None;
        egui::Window::new("AI の返答を取り込む")
            .open(&mut open)
            .default_size([560.0, 480.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.label("今のレシピとの違いです。取り込む変更に印を付けてください（取り込んだあとも元に戻すで取り消せます）。");
                ui.horizontal(|ui| {
                    if ui.small_button("全部選ぶ").clicked() {
                        rv.accept.iter_mut().for_each(|a| *a = true);
                    }
                    if ui.small_button("全部外す").clicked() {
                        rv.accept.iter_mut().for_each(|a| *a = false);
                    }
                    let n = rv.accept.iter().filter(|a| **a).count();
                    ui.label(RichText::new(format!("{n} / {} を選択", rv.accept.len())).color(COLOR_DIM));
                });
                ui.separator();
                egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
                    egui::Grid::new("review_grid").num_columns(3).striped(true).show(ui, |ui| {
                        for (c, a) in rv.changes.iter().zip(rv.accept.iter_mut()) {
                            let col = match c.kind {
                                vmon_core::merge::ChangeKind::Added => COLOR_OK,
                                vmon_core::merge::ChangeKind::Removed => COLOR_BAD,
                                vmon_core::merge::ChangeKind::Changed => COLOR_WARN,
                            };
                            ui.checkbox(a, "");
                            let head = if c.key.is_empty() { c.section.label().to_string() } else { format!("{} {}", c.section.label(), c.key) };
                            ui.horizontal(|ui| {
                                ui.colored_label(col, c.kind.label());
                                ui.label(RichText::new(head).strong());
                            });
                            ui.label(RichText::new(&c.summary).monospace().small());
                            ui.end_row();
                        }
                    });
                });
                ui.label(RichText::new("拘束とモディファイアは一覧ごと置き換えます。削除した図形を参照している拘束は、取り込んだあと診断に出ます。").color(COLOR_DIM).small());
                ui.horizontal(|ui| {
                    if ui.button(RichText::new("選んだ変更を取り込む").strong()).clicked() {
                        action = Some("merge");
                    }
                    if ui.button("全部置き換える").clicked() {
                        action = Some("replace");
                    }
                    if ui.button("やめる").clicked() {
                        action = Some("cancel");
                    }
                });
            });
        if !open {
            action = Some("cancel");
        }
        match action {
            Some("merge") => {
                let rv = self.review.take().unwrap();
                let n = rv.accept.iter().filter(|a| **a).count();
                let merged = vmon_core::merge::merge(&self.recipe, &rv.new, &rv.changes, &rv.accept);
                self.edit(None, |r| *r = merged);
                self.selected = self.selected.filter(|s| *s < self.recipe.entities.len());
                self.selected2 = None;
                let errs = self.ev.error_count();
                self.set_status(errs == 0, format!("{n} か所の変更を取り込みました{}", if errs > 0 { format!("（エラー {errs} 件。診断を確認してください）") } else { String::new() }));
            }
            Some("replace") => {
                let rv = self.review.take().unwrap();
                self.replace_recipe(rv.new);
                self.set_status(true, "レシピを置き換えました");
            }
            Some(_) => {
                self.review = None;
            }
            None => {}
        }
    }
}

impl VectorMonApp {
    fn import_notes_window(&mut self, ctx: &egui::Context) {
        if self.import_notes.is_empty() {
            return;
        }
        let mut open = true;
        let mut close = false;
        egui::Window::new("SVG の読み込み")
            .open(&mut open)
            .default_width(420.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.label("次のものは読み込まなかったか、形を近似しました。");
                ui.separator();
                for n in &self.import_notes {
                    ui.label(format!("・{n}"));
                }
                ui.separator();
                ui.label(RichText::new("寸法は数のまま入っています。「変数に」や拘束で、あとからレシピらしく直せます。").color(COLOR_DIM).small());
                if ui.button("閉じる").clicked() {
                    close = true;
                }
            });
        if !open || close {
            self.import_notes.clear();
        }
    }
}
