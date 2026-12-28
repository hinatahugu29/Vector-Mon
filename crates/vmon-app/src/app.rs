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

pub(crate) mod files;
mod menu;
mod windows;

pub const GUIDE: &str = include_str!("../../../docs/recipe-guide.md");
/// 使い方の説明書（「キーとマウスの一覧」の窓に使う。全体は絵があるのでブラウザーで見る）。
pub const MANUAL: &str = include_str!("../../../docs/manual.md");
pub const MANUAL_URL: &str = "https://github.com/hinatahugu29/Vector-Mon/blob/main/docs/manual.md";

/// 範囲の両端の点検を、最後の編集からこれだけ待ってから作り直す。
pub const RANGES_WAIT: Duration = Duration::from_millis(300);
/// 見た目の点検がこれ以上かかるレシピでは、編集が続く間は作り直さない（1 フレームの目安の半分）。
pub const LOOKS_SLOW: Duration = Duration::from_millis(8);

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
    /// フォントの kern 表で字の組を詰める。
    pub kerning: bool,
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
    /// 開いたとき・保存したときの内容。編集や「元に戻す」でこれと同じになったら、未保存の印を消す。
    /// None はまだどこにもない内容（SVG の読み込みなど。保存するまで印を消さない）。セットの分は `SetState` が持つ。
    pub(crate) saved: Option<Recipe>,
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
    /// 未保存の変更があるまま別のものを開こうとしたときの、行き先（確認の窓を出している間だけ Some）。
    pub(crate) leave: Option<files::Leave>,
    /// 「キーとマウスの一覧」の窓を開いているか。
    pub keys_open: bool,
    allow_close: bool,
    last_title: String,
    pub new_param_name: String,
    pub new_kind: String,
    /// 合成後の輪郭のキャッシュ（rev が変わったら作り直す）。
    outline_cache: Option<(u64, vmon_core::outline::Outline)>,
    /// 見た目の点検のキャッシュ（rev が変わったら作り直す）。
    /// 3 つ目は作るのにかかった時間（重いレシピでは、編集が続く間は作り直さない）。
    looks_cache: Option<(u64, vmon_core::looks::LookReport, Duration)>,
    /// パラメータで変わる図形のキャンバス強調用（rev とパラメータ名ごと）。
    affects_cache: Option<(u64, String, Vec<usize>)>,
    /// 範囲の両端の点検のキャッシュ（rev が変わったら作り直す）。
    ranges_cache: Option<(u64, vmon_core::ranges::RangeReport)>,
    /// 最後にレシピを作り直した時刻（範囲の両端の点検を、編集が止まるまで待たせる）。
    edited_at: Instant,
    pub new_mod_kind: String,
    /// 「揃える」で、拘束に加えて位置を式にする。
    pub align_as_expr: bool,
    pub new_constraint: vmon_core::recipe::Constraint,
    /// 開いているアイコンセット（なければ単体のレシピを編集）。
    pub set: Option<crate::setview::SetState>,
    /// 画素の揃いを調べる大きさ（0 ならキャンバスの大きさ）。
    pub pixel_size: u32,
    /// AI への修正依頼のウィンドウ（開いているか、依頼の文）。
    pub ai_window: (bool, String),
    /// ファイルを最後に読み書きしたときの中身の印。保存の前に、外で変わっていないかを確かめる。
    pub(crate) seen: std::collections::BTreeMap<PathBuf, u64>,
    /// 保存しようとしたファイルが外で変わっていたときの確認（開いているときだけ Some）。
    pub(crate) conflict: Option<files::Conflict>,
    /// 「文字をパスにする」のウィンドウ（開いているときだけ Some）。
    pub text_window: Option<TextWindow>,
    pub new_color_name: String,
}

impl VectorMonApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        setup_style(&cc.egui_ctx);
        crate::dialog::set_owner(cc);
        let settings = Settings::load();
        let session = storage::load_session();
        let recipe = session
            .as_ref()
            .map(|s| s.recipe.clone())
            .unwrap_or_else(|| Recipe::from_json_str(SAMPLES[0].1).unwrap_or_default());
        let mut app = Self::with_state(settings, recipe);
        app.start(session, initial);
        app
    }

    /// 起動したとき: 自動保存とファイルの指定から、最初に開くものを決める。
    pub(crate) fn start(&mut self, session: Option<storage::Session>, initial: Option<PathBuf>) {
        // ファイルを指定して起動しても、落ちる前の未保存の変更があれば先に戻し、確かめてから開く
        if let Some(s) = session
            && (initial.is_none() || s.has_unsaved())
        {
            self.restore_session(s);
        }
        if let Some(p) = initial {
            self.open_path(p);
        }
    }

    /// 設定とレシピから作る（ファイルや自動保存は読まない。テストからも使う）。
    pub fn with_state(settings: Settings, recipe: Recipe) -> Self {
        let ev = evaluate(&recipe);
        Self {
            saved: Some(recipe.clone()),
            recipe,
            ev,
            rev: 1,
            history: History::default(),
            edit_key: None,
            path: None,
            dirty: false,
            selected: None,
            selected2: None,
            align_as_expr: false,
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
            leave: None,
            seen: std::collections::BTreeMap::new(),
            conflict: None,
            keys_open: false,
            allow_close: false,
            last_title: String::new(),
            new_param_name: String::new(),
            new_kind: "circle".into(),
            new_mod_kind: "subtract".into(),
            outline_cache: None,
            looks_cache: None,
            affects_cache: None,
            ranges_cache: None,
            edited_at: Instant::now(),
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
        self.edited_at = Instant::now();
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
        self.autosave_due = Some(Instant::now() + Duration::from_secs(2));
        self.reevaluate();
        self.refresh_dirty();
        true
    }

    /// 未保存の印を、保存済みの内容と比べて付け直す（`reevaluate` でセットへ書き分けたあとに呼ぶ）。
    fn refresh_dirty(&mut self) {
        self.dirty = match &self.set {
            // どのアイコンのものでもない図形は書く先がないので、いつも未保存とする
            Some(st) => st.current.is_none_or(|c| st.icon_dirty[c] || st.set_dirty),
            None => self.saved.as_ref() != Some(&self.recipe),
        };
    }

    /// レシピ以外（セットのバリエーションなど）を変えたとき: 少し待って自動保存する。
    pub fn touch_autosave(&mut self) {
        self.autosave_due = Some(Instant::now() + Duration::from_secs(2));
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
        self.autosave_due = Some(Instant::now() + Duration::from_secs(2));
        self.reevaluate();
        self.refresh_dirty();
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

    /// 選んだ図形を、最初に選んだ図形に揃える（拘束を付け、`align_as_expr` なら位置も式にする）。
    pub fn align_shapes(&mut self, shapes: &[usize], edge: vmon_core::align::Edge) {
        let mut r = self.recipe.clone();
        let rep = vmon_core::align::align(&mut r, shapes, edge, self.align_as_expr);
        if r != self.recipe {
            self.edit(None, |cur| *cur = r);
        }
        let mut msg = format!("{}を揃えました（{} 個）", edge.label(), rep.aligned.len());
        if !rep.skipped.is_empty() {
            let list: Vec<String> = rep.skipped.iter().map(|(id, m)| format!("{id}: {m}")).collect();
            msg = format!("{}{}", if rep.aligned.is_empty() { String::new() } else { msg + "。" }, format_args!("揃えられなかった図形があります（{}）", list.join(" / ")));
        }
        self.set_status(rep.skipped.is_empty(), msg);
    }

    /// 選んだ図形を、ひとかたまりのままキャンバスの中央へ動かす。
    pub fn center_shapes(&mut self, shapes: &[usize], horizontal: bool) {
        let what = if horizontal { "左右" } else { "上下" };
        let mut r = self.recipe.clone();
        let moved = match vmon_core::align::center_on_canvas(&mut r, shapes, horizontal, self.align_as_expr) {
            Ok(m) => m,
            Err(m) => return self.set_status(false, format!("中央に動かせませんでした: {m}")),
        };
        if !moved {
            return self.set_status(true, format!("もう{what}の中央にあります"));
        }
        let broken = |ev: &Evaluation| ev.constraints.iter().filter(|c| c.state == vmon_core::constraints::ConstraintState::Violated).count();
        let before = broken(&self.ev);
        self.edit(None, |cur| *cur = r);
        if broken(&self.ev) > before {
            self.set_status(false, format!("キャンバスの{what}の中央へ動かしましたが、選んでいない図形との拘束が崩れました"));
        } else {
            self.set_status(true, format!("キャンバスの{what}の中央へ動かしました"));
        }
    }

    /// 見えている図形を全部選ぶ（非表示と、隠している作図補助線は選ばない）。
    pub fn select_all(&mut self) {
        let mut v: Vec<usize> = self.ev.scene.iter().filter(|s| !s.copy && (!s.construction || self.settings.show_construction)).map(|s| s.entity).collect();
        v.sort_unstable();
        v.dedup();
        self.selected2 = None;
        self.canvas.node_sel = None;
        let primary = self.selected;
        self.set_selection(&v, primary);
        self.set_status(true, format!("{} 個の図形を選びました", v.len()));
    }

    /// 選んだ図形を等間隔に並べる（間隔は新しいパラメータ）。
    pub fn distribute_shapes(&mut self, shapes: &[usize], horizontal: bool) {
        let mut r = self.recipe.clone();
        match vmon_core::align::distribute(&mut r, shapes, horizontal) {
            Ok(name) => {
                self.edit(None, |cur| *cur = r);
                self.set_status(true, format!("等間隔に並べました。間隔はパラメータ ${name} で変えられます"));
            }
            Err(m) => self.set_status(false, format!("等間隔にできませんでした: {m}")),
        }
    }

    // ---- ファイル ----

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
            let gone = self.remove_entities(&sel);
            self.removed_status(gone, format!("{} 個の図形を切り取りました（Ctrl+V で貼り付け）", sel.len()));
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
        let gone = self.remove_entities(sel);
        self.removed_status(gone, format!("{} 個の図形を削除しました", sel.len()));
    }

    pub fn delete_entity(&mut self, i: usize) {
        let id = self.recipe.entities[i].id.clone();
        let gone = self.remove_entities(&[i]);
        self.removed_status(gone, format!("図形「{id}」を削除しました"));
    }

    fn remove_entities(&mut self, sel: &[usize]) -> vmon_core::recipe::Removed {
        self.selected2 = None;
        let mut gone = Default::default();
        self.edit(None, |r| gone = r.remove_entities(sel));
        self.set_selection(&[], None);
        gone
    }

    /// 図形を消した知らせに、一緒に消したものと、参照が切れた数を添える。
    fn removed_status(&mut self, gone: vmon_core::recipe::Removed, mut msg: String) {
        if gone.modifiers > 0 {
            msg.push_str(&format!("。対象か型がなくなったモディファイア {} 個も消しました", gone.modifiers));
        }
        if gone.broken_refs > 0 {
            msg.push_str(&format!("。参照していた {} か所はエラー・未評価になります", gone.broken_refs));
        }
        if gone != Default::default() {
            msg.push_str("（元に戻すで復元できます）");
        }
        self.set_status(gone.broken_refs == 0, msg);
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
        self.leave_window(&ctx);
        self.conflict_window(&ctx);
        self.dropped_files(&ctx);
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
            // 既定の窓の幅でも全部のツールが見えるように折り返す
            ui.horizontal_wrapped(|ui| {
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
        self.keys_window(&ctx);
        self.ai_request_window(&ctx);
        self.text_path_window(&ctx);
        crate::setview::variants_window(self, &ctx);
    }
}

/// 貼り付けたレシピの取り込み待ち。
pub struct Review {
    pub new: Recipe,
    pub changes: Vec<vmon_core::merge::Change>,
    pub accept: Vec<bool>,
    /// 取り込む前と後の絵（`accept` が変わったときだけ作り直す）。
    pub pics: Option<ReviewPics>,
}

/// 取り込みの前後比較の絵と要約。
pub struct ReviewPics {
    /// どの印のときに作ったか。
    pub accept: Vec<bool>,
    pub before: egui::TextureHandle,
    pub after: egui::TextureHandle,
    /// キャンバスの大きさが変わるときは作らない。
    pub diff: Option<egui::TextureHandle>,
    pub summary: ReviewSummary,
}

/// 前後比較の数の要約（絵を除いたもの）。
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewSummary {
    /// 違う画素の数と、全体の画素の数（違いの絵を作れないときは None）。
    pub changed: Option<(usize, usize)>,
    /// 取り込んだ後のエラーと満たしていない拘束の数（前の数も並べる）。
    pub errors: (usize, usize),
    pub violated: (usize, usize),
}

/// 比較の絵（premultiplied RGBA と大きさ）。
pub type Rgba = (Vec<u8>, [usize; 2]);

impl Review {
    /// 選んだ変更を取り込んだ後の絵を、今の絵と並べて作る。`px` は長辺のピクセル数。
    /// 返すのは（前, 後, 違い）の絵と要約。背景は透明で、前景は明るい背景向けの色。
    pub fn preview(&self, old: &Recipe, ev: &vmon_core::Evaluation, px: u32) -> (Rgba, Rgba, Option<Rgba>, ReviewSummary) {
        use vmon_core::constraints::ConstraintState;
        use vmon_core::render::{RenderOptions, diff_rgba, render_icon};
        let merged = vmon_core::merge::merge(old, &self.new, &self.changes, &self.accept);
        let after_ev = vmon_core::evaluate(&merged);
        let pic = |ev: &vmon_core::Evaluation| -> Rgba {
            let opts = RenderOptions { foreground: FG_ON_LIGHT, background: ev.background };
            match render_icon(ev, px, &opts) {
                Some(pm) => {
                    let size = [pm.width() as usize, pm.height() as usize];
                    (pm.take(), size)
                }
                None => (vec![0; 4], [1, 1]),
            }
        };
        let (b, a) = (pic(ev), pic(&after_ev));
        let diff = (b.1 == a.1).then(|| {
            let (d, n) = diff_rgba(&b.0, &a.0);
            ((d, b.1), n)
        });
        let violated = |ev: &vmon_core::Evaluation| ev.constraints.iter().filter(|c| c.state == ConstraintState::Violated).count();
        let summary = ReviewSummary {
            changed: diff.as_ref().map(|(_, n)| (*n, b.1[0] * b.1[1])),
            errors: (ev.error_count(), after_ev.error_count()),
            violated: (violated(ev), violated(&after_ev)),
        };
        (b, a, diff.map(|(d, _)| d), summary)
    }
}

