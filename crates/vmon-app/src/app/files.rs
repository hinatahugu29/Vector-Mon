//! ファイル（開く・保存・読み込み・書き出し・コピーと貼り付け・自動保存）。

use super::*;

/// 今の編集をやめて、別のものへ移る操作（未保存の変更があれば、確かめてから行う）。
#[derive(Debug, Clone, PartialEq)]
pub enum Leave {
    New,
    Sample(usize),
    /// レシピ・SVG・セットのどれか（中身で見分ける）。
    Open(PathBuf),
    OpenSet(PathBuf),
    CloseSet,
}

/// 保存しようとしたら、外で変わっていたファイル。
#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    pub files: Vec<PathBuf>,
    /// 上書きできたら、続けてアプリを閉じる（「保存して閉じる」から来たとき）。
    pub close: bool,
}

impl VectorMonApp {
    /// ファイルの今の中身を「見たもの」として覚える（読んだ・書いた直後に呼ぶ）。
    pub(crate) fn mark_seen(&mut self, p: &std::path::Path) {
        match storage::stamp(p) {
            Some(h) => self.seen.insert(p.to_path_buf(), h),
            None => self.seen.remove(p),
        };
    }

    /// 最後に見たあと、外で書き換えられたか。消えたファイルは作り直せばよいので数えない。
    pub(crate) fn changed_outside(&self, p: &std::path::Path) -> bool {
        self.seen.get(p).is_some_and(|old| storage::stamp(p).is_some_and(|now| now != *old))
    }

    /// 外で変わったファイルがあれば確認の窓を出し、true を返す（まだ何も書かない）。
    pub(crate) fn ask_conflict(&mut self, targets: Vec<PathBuf>) -> bool {
        let files: Vec<PathBuf> = targets.into_iter().filter(|p| self.changed_outside(p)).collect();
        if files.is_empty() {
            return false;
        }
        self.set_status(false, "ファイルが外で変わっていたので、まだ保存していません");
        self.conflict = Some(Conflict { files, close: false });
        true
    }

    /// 確認の窓の「上書きする」。見せたファイルだけを上書きし、そのあとに変わったものはもう一度確かめる。
    pub(crate) fn conflict_overwrite(&mut self) {
        let Some(c) = self.conflict.take() else { return };
        for p in &c.files {
            self.mark_seen(p);
        }
        self.save(false);
        if let Some(n) = &mut self.conflict {
            n.close = c.close;
        }
        self.leave_saved();
    }

    /// 確認の窓の「読み直す」。読めなければ今の編集を残す。
    pub(crate) fn conflict_reload(&mut self) {
        self.conflict = None;
        self.leave = None;
        self.close_dialog = false;
        match self.set.as_ref().map(|s| (s.path.clone(), s.current.map(|c| s.icons[c].path.clone()))) {
            Some((set, icon)) => {
                self.open_set_now(set);
                // 同じアイコンを開いたままにする
                if let Some(i) = self.set.as_ref().and_then(|s| s.icons.iter().position(|x| Some(&x.path) == icon.as_ref())) {
                    self.open_set_icon(i);
                }
            }
            None => {
                if let Some(p) = self.path.clone() {
                    self.open_path_now(p);
                }
            }
        }
    }

    pub(crate) fn conflict_cancel(&mut self) {
        self.conflict = None;
        self.leave = None;
        self.close_dialog = false;
    }

    /// 別のものへ移る。未保存の変更があれば、移る前に確認の窓を出す。
    pub fn go(&mut self, to: Leave) {
        if self.has_unsaved() {
            self.leave = Some(to);
        } else {
            self.go_now(to);
        }
    }

    /// 確かめたあとの本体。開けなかったときは、今の編集をそのまま残す。
    pub(crate) fn go_now(&mut self, to: Leave) {
        match to {
            Leave::New => {
                self.set = None;
                self.load_recipe_fresh(Recipe::default(), None);
                self.set_status(true, "新しいレシピです");
            }
            Leave::Sample(i) => match Recipe::from_json_str(SAMPLES[i].1) {
                Ok(r) => {
                    self.set = None;
                    self.load_recipe_fresh(r, None);
                    self.set_status(true, format!("サンプル「{}」を開きました", SAMPLES[i].0));
                }
                Err(e) => self.set_status(false, e),
            },
            Leave::Open(p) => self.open_path_now(p),
            Leave::OpenSet(p) => self.open_set_now(p),
            Leave::CloseSet => self.close_set_now(),
        }
    }

    /// 履歴を区切ってレシピを開く（ファイル・セットのアイコンを開いたとき）。
    ///
    /// 前のレシピへ「元に戻す」で戻れると、保存先だけが新しいファイルのままになり、上書きしてしまう。
    /// 開いたままの窓に残った前のレシピも、同じ理由で持ち越さない。
    pub fn load_recipe_fresh(&mut self, r: Recipe, path: Option<PathBuf>) {
        self.saved = Some(r.clone());
        self.recipe = r;
        self.history = History::default();
        self.edit_key = None;
        self.selected = None;
        self.selected2 = None;
        self.canvas.drag = None;
        self.canvas.node_sel = None;
        self.canvas.cancel_drawing();
        self.path = path;
        self.dirty = false;
        self.canvas.reset_view();
        self.reevaluate();
        self.review = None;
        if self.json.open {
            self.open_json_window();
        }
        // 次に起動したときに、今開いたものが出るようにする
        self.touch_autosave();
    }

    pub fn load_sample(&mut self, i: usize) {
        self.go(Leave::Sample(i));
    }

    /// SVG を読んで、保存していない新しいレシピにする（読めなかったものは「SVG の読み込み」の窓に出す）。
    fn import_svg_now(&mut self, p: PathBuf) {
        let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| vmon_core::import::from_svg(&t, &name)) {
            Ok(im) => {
                self.set = None;
                let n = im.recipe.entities.len();
                self.load_recipe_fresh(im.recipe, None);
                self.dirty = true;
                self.saved = None;
                self.settings.add_recent(&p);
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
        if let Some(p) = crate::dialog::file_dialog().add_filter("SVG", &["svg"]).pick_file() {
            self.open_path(p);
        }
    }

    pub fn open_dialog(&mut self) {
        if let Some(p) = crate::dialog::file_dialog()
            .add_filter("レシピ JSON", &["json"])
            .add_filter("SVG（下書きとして読み込む）", &["svg"])
            .pick_file()
        {
            self.open_path(p);
        }
    }

    pub fn open_path(&mut self, p: PathBuf) {
        self.go(Leave::Open(p));
    }

    /// 最近使ったファイルを開く。もうないものは一覧から外す。
    pub fn open_recent(&mut self, p: PathBuf) {
        if p.exists() {
            self.open_path(p);
        } else {
            self.settings.remove_recent(&p);
            self.set_status(false, format!("{} が見つからないので、一覧から外しました", p.display()));
        }
    }

    /// 窓に落とされたファイルを「開く」と同じように開く。乗せている間は案内を出す。
    pub(crate) fn dropped_files(&mut self, ctx: &egui::Context) {
        let (hovering, paths) = ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect::<Vec<_>>()));
        if hovering {
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
            let r = ctx.content_rect();
            p.rect_filled(r, 0.0, egui::Color32::from_black_alpha(170));
            p.text(r.center(), egui::Align2::CENTER_CENTER, "離すと開きます（レシピ・セットの JSON か SVG）", egui::FontId::proportional(22.0), egui::Color32::WHITE);
        }
        let Some(first) = paths.first() else { return };
        // 開けない種類なら、未保存の確認を出す前に断る
        if !first.extension().is_some_and(|e| e.eq_ignore_ascii_case("json") || e.eq_ignore_ascii_case("svg")) {
            self.set_status(false, format!("{} は開けません。レシピかセットの JSON、または SVG を落としてください", first.display()));
            return;
        }
        self.open_path(first.clone());
        if paths.len() > 1 {
            let (ok, m) = self.status.take().map_or((true, String::new()), |(ok, m, _)| (ok, m + "。"));
            self.set_status(ok, format!("{m}一度に開けるのは 1 つなので、最初のファイルだけにしました"));
        }
    }

    fn open_path_now(&mut self, p: PathBuf) {
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
            self.import_svg_now(p);
            return;
        }
        if std::fs::read_to_string(&p).is_ok_and(|t| t.contains("\"vector-mon/set\"")) {
            self.open_set_now(p);
            return;
        }
        match std::fs::read_to_string(&p)
            .map_err(|e| e.to_string())
            .and_then(|t| Recipe::from_ai_text(&t))
        {
            Ok(r) => {
                let unknown = r.unknown_fields();
                self.set = None;
                self.load_recipe_fresh(r, Some(p.clone()));
                self.mark_seen(&p);
                if unknown.is_empty() {
                    self.set_status(true, format!("{} を開きました", p.display()));
                } else {
                    self.set_status(true, format!("{} を開きました。このアプリの知らない項目（{}）は、保存してもそのまま残します", p.display(), unknown.join("、")));
                }
                self.settings.add_recent(&p);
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
            if let Some(p) = crate::dialog::file_dialog().add_filter("レシピ JSON", &["json"]).set_file_name(format!("{}.json", file_stem(&self.recipe))).save_file() {
                match write_atomic(&p, self.recipe.to_json_pretty().as_bytes()) {
                    Ok(()) => self.set_status(true, format!("単体のレシピとして保存しました: {}", p.display())),
                    Err(e) => self.set_status(false, format!("保存できません: {e}")),
                }
            }
            return;
        }
        let path = match (&self.path, save_as) {
            (Some(p), false) => Some(p.clone()),
            _ => crate::dialog::file_dialog()
                .add_filter("レシピ JSON", &["json"])
                .set_file_name(format!("{}.json", file_stem(&self.recipe)))
                .save_file(),
        };
        let Some(path) = path else { return };
        // 保存先を選んだときは、選ぶ窓が上書きを確かめている
        if !save_as && self.path.as_ref() == Some(&path) && self.ask_conflict(vec![path.clone()]) {
            return;
        }
        match write_atomic(&path, self.recipe.to_json_pretty().as_bytes()) {
            Ok(()) => {
                self.dirty = false;
                self.saved = Some(self.recipe.clone());
                self.mark_seen(&path);
                self.set_status(true, format!("{} に保存しました", path.display()));
                self.settings.add_recent(&path);
                self.path = Some(path);
            }
            Err(e) => self.set_status(false, format!("保存できません: {e}")),
        }
    }

    pub fn export_svg(&mut self) {
        if let Some(path) = crate::dialog::file_dialog()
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

    /// パラメータの範囲の両端の点検。レシピを 2 × パラメータ数だけ作り直すので、
    /// ドラッグなどで編集が続いている間（最後の編集から 0.3 秒）は前の結果のまま待つ。
    /// 戻り値の bool は「前の結果のまま（作り直し待ち）」。
    pub fn ranges(&mut self) -> (&vmon_core::ranges::RangeReport, bool) {
        let fresh = self.ranges_cache.as_ref().map(|(r, _)| *r) == Some(self.rev);
        let busy = self.edited_at.elapsed() < RANGES_WAIT;
        if !fresh && (self.ranges_cache.is_none() || !busy) {
            let rep = vmon_core::ranges::check_ranges(&self.recipe);
            self.ranges_cache = Some((self.rev, rep));
        }
        let stale = self.ranges_cache.as_ref().map(|(r, _)| *r) != Some(self.rev);
        (&self.ranges_cache.as_ref().unwrap().1, stale)
    }

    /// パラメータを範囲の端の値にしてみる（Undo で戻せる）。
    pub fn try_param_value(&mut self, name: &str, value: f64) {
        let Some(i) = self.recipe.parameters.0.iter().position(|p| p.name == name) else { return };
        if self.edit(None, |r| r.parameters.0[i].value = vmon_core::recipe::Num::Lit(value)) {
            self.set_status(true, format!("{name} を {} にしました（Ctrl+Z で戻せます）", vmon_core::recipe::fmt_num(value)));
        }
    }

    /// パラメータ `name` を動かすと描かれ方が変わる図形（パラメータ欄の行を指したときの強調用）。
    pub fn param_affects(&mut self, name: &str) -> &[usize] {
        let fresh = self.affects_cache.as_ref().is_some_and(|(r, n, _)| *r == self.rev && n == name);
        if !fresh {
            let v = vmon_core::edit::param_affects(&self.recipe, &self.ev, name);
            self.affects_cache = Some((self.rev, name.to_string(), v));
        }
        &self.affects_cache.as_ref().unwrap().2
    }

    /// 見た目の点検（線幅込みで崩れて見える形）。編集のたびに作り直す。
    /// 図形どうしの組を調べるので図形が多いと重い。前回 LOOKS_SLOW 以上かかったときだけ、
    /// 編集が続いている間（最後の編集から RANGES_WAIT）は前の結果のまま待つ。bool は「前の結果のまま」。
    pub fn looks(&mut self) -> (&vmon_core::looks::LookReport, bool) {
        let cached = self.looks_cache.as_ref().map(|(r, _, t)| (*r, *t));
        let fresh = cached.is_some_and(|(r, _)| r == self.rev);
        let slow = cached.is_some_and(|(_, t)| t >= LOOKS_SLOW);
        let busy = self.edited_at.elapsed() < RANGES_WAIT;
        if !fresh && !(slow && busy) {
            let t = Instant::now();
            let rep = vmon_core::looks::check_looks(&self.recipe, &self.ev);
            self.looks_cache = Some((self.rev, rep, t.elapsed()));
        }
        let c = self.looks_cache.as_ref().unwrap();
        (&c.1, c.0 != self.rev)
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
        if let Some(path) = crate::dialog::file_dialog()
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

    /// 選んでいる図形（なければ描かれている全部）に「広げた形」モディファイアを足す（あとから寸法を変えてもついてくる）。
    pub fn add_offset_modifier(&mut self, d: f64, round: bool) {
        let sel = self.selection();
        let ids: Vec<String> = if sel.is_empty() {
            self.recipe.entities.iter().filter(|e| !e.hidden && !e.construction).map(|e| e.id.clone()).collect()
        } else {
            sel.iter().filter_map(|&i| self.recipe.entities.get(i)).map(|e| e.id.clone()).collect()
        };
        if ids.is_empty() {
            self.set_status(false, "広げる図形がありません");
            return;
        }
        let n = ids.len();
        self.edit(None, |r| {
            r.modifiers.push(vmon_core::recipe::Modifier {
                kind: "offset".into(),
                entities: ids,
                amount: Some(vmon_core::recipe::Num::lit(d)),
                join: (!round).then(|| "miter".into()),
                ..Default::default()
            })
        });
        self.set_status(true, format!("「広げた形」モディファイアを足しました（図形 {n}。幅と角はモディファイア欄で変えられます）"));
    }

    /// モディファイアを足す。選んでいる図形を対象にする。
    /// 引き算・交差は、2 つ以上選んでいればいちばん上に描く図形（並びで最後）を型、残りを切られる図形に、
    /// 1 つだけなら、それを型にして「それより前に描く図形すべて」を切る。
    pub fn add_modifier(&mut self, kind: &str) {
        let sel = self.selection();
        let id = |i: usize| self.recipe.entities[i].id.clone();
        let mut m = vmon_core::recipe::Modifier {
            kind: kind.to_string(),
            count: match kind {
                "rotate_array" => Some(vmon_core::recipe::Num::Lit(6.0)),
                "linear_array" => Some(vmon_core::recipe::Num::Lit(3.0)),
                _ => None,
            },
            dy: (kind == "linear_array").then_some(vmon_core::recipe::Num::Lit(6.0)),
            amount: (kind == "offset").then_some(vmon_core::recipe::Num::Lit(1.0)),
            ..Default::default()
        };
        let msg = if kind == "subtract" || kind == "intersect" {
            match sel.iter().copied().max() {
                None => "「型の図形」に、切り抜きに使う図形を入れてください（図形を選んで「選択を入れる」）".to_string(),
                Some(top) => {
                    m.cutters = vec![id(top)];
                    m.entities = sel.iter().copied().filter(|&i| i != top).map(id).collect();
                    if m.entities.is_empty() {
                        format!("「{}」を型にして、それより前（下）に描く図形すべてを切ります", id(top))
                    } else {
                        format!("いちばん上の「{}」を型にして、ほかの {} 個を切ります（逆にするときは欄の「選択を入れる」で）", id(top), m.entities.len())
                    }
                }
            }
        } else {
            m.entities = sel.iter().copied().map(id).collect();
            if m.entities.is_empty() {
                "「対象」に図形を入れてください（図形を選んで「選択を入れる」）".to_string()
            } else {
                format!("図形 {} 個を対象にして足しました", m.entities.len())
            }
        };
        self.edit(None, |r| r.modifiers.push(m));
        self.set_status(true, msg);
    }

    /// 切り抜き `mi` の「型より前の全部を切る」を付ける・外す。
    /// 外すときは、今切られている図形を書き出して始める。切っている図形がなければ、選んでいる図形（型を除く）を入れる。
    /// どちらもなければ外さずに、どうすればよいかを知らせる（entities が空のままだと「前の全部」の意味に戻るため）。
    pub fn set_cut_all_before(&mut self, mi: usize, on: bool) {
        let Some(m) = self.recipe.modifiers.get(mi) else { return };
        if on {
            self.edit(None, |r| r.modifiers[mi].entities.clear());
            return;
        }
        let cutters = m.cutters.clone();
        let mut ids = self.cut_targets(mi);
        if ids.is_empty() {
            ids = self
                .selection()
                .into_iter()
                .filter_map(|i| self.recipe.entities.get(i))
                .map(|e| e.id.clone())
                .filter(|id| !cutters.contains(id))
                .collect();
        }
        if ids.is_empty() {
            self.set_status(false, "切られる図形がまだないので外せません。切りたい図形を選んでから外すか、欄の「選択を入れる」を使ってください");
            return;
        }
        let n = ids.len();
        self.edit(None, |r| r.modifiers[mi].entities = ids);
        self.set_status(true, format!("切られる図形を {n} 個書き出しました（欄で足し引きできます）"));
    }

    /// 切り抜き `mi` が今切っている図形の id（描く図形の並び順。複製は元の図形で数える）。
    pub fn cut_targets(&self, mi: usize) -> Vec<String> {
        let Some(ci) = self.ev.cuts.iter().position(|c| c.modifier == mi) else { return Vec::new() };
        let mut idx: Vec<usize> = self.ev.scene.iter().filter(|it| !it.copy && it.cuts.iter().any(|r| r.cut == ci)).map(|it| it.entity).collect();
        idx.sort_unstable();
        idx.dedup();
        idx.into_iter().filter_map(|i| self.recipe.entities.get(i)).map(|e| e.id.clone()).collect()
    }

    pub fn copy_outline_svg(&mut self, ctx: &egui::Context) {
        ctx.copy_text(vmon_core::outline::to_outline_svg(&self.ev, &self.recipe.name, vmon_core::outline::DEFAULT_TOL));
        self.set_status(true, "輪郭 SVG（1 本のパス）をクリップボードへコピーしました");
    }

    pub fn export_png(&mut self) {
        if let Some(path) = crate::dialog::file_dialog()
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

    /// 書き出しと同じ PNG（大きさ・背景・色）を画像としてクリップボードへ。
    pub fn copy_png(&mut self, ctx: &egui::Context) {
        let fg = if self.settings.dark_canvas { FG_ON_DARK } else { FG_ON_LIGHT };
        let opts = RenderOptions::from_eval(&self.ev, fg);
        match vmon_core::render::render_icon(&self.ev, self.settings.png_size, &opts) {
            Some(pm) => {
                ctx.copy_image(egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data()));
                self.set_status(true, format!("PNG（{} px）をクリップボードへコピーしました", self.settings.png_size));
            }
            None => self.set_status(false, "PNG を作れません"),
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
                    self.review = Some(Review { accept: vec![true; n], changes, new: r, pics: None });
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

    pub(crate) fn flush_autosave(&mut self, force: bool) {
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
        let mut files: Vec<&PathBuf> = Vec::new();
        match &self.set {
            Some(st) => {
                files.extend(st.icons.iter().zip(&st.icon_dirty).filter(|(_, d)| **d).map(|(i, _)| &i.path));
                files.push(&st.path);
            }
            None => files.extend(&self.path),
        }
        storage::Session {
            seen: files.into_iter().filter_map(|p| self.seen.get(p).map(|h| (p.clone(), *h))).collect(),
            path: self.path.clone(),
            dirty: self.dirty,
            recipe: self.recipe.clone(),
            set: self.set.as_ref().map(|st| storage::SetSession {
                path: st.path.clone(),
                set: st.set_dirty.then(|| st.set.clone()),
                base: (!st.set_dirty).then(|| st.set.clone()),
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

    /// 変更を捨てて閉じるときの自動保存: 次の起動で、捨てた変更を戻さない。
    /// ファイルがあれば開き直すだけにし、まだファイルのないレシピは、開いたときの内容（なければ空）にする。
    pub(crate) fn discarded_session(&self) -> storage::Session {
        let mut s = self.session();
        s.dirty = false;
        match &mut s.set {
            Some(ss) => {
                ss.set = None;
                ss.icons.clear();
            }
            None => s.recipe = self.saved.clone().unwrap_or_default(),
        }
        s
    }

    /// 未保存の変更があるか（開いているレシピか、セットのどこか）。
    pub fn has_unsaved(&self) -> bool {
        self.dirty || self.set.as_ref().is_some_and(crate::setview::SetState::any_dirty)
    }

    /// 前回の自動保存から戻す。未保存の変更がなければファイルから開き直す。
    pub(crate) fn restore_session(&mut self, s: storage::Session) {
        let unsaved = s.has_unsaved();
        if let Some(ss) = s.set {
            self.restore_set_session(ss, s.path.as_deref(), &s.seen);
            if self.set.is_some() {
                return;
            }
            // セットを開けず、未保存の変更もない: 開いていたアイコンだけを、ファイルの内容で開く
            if !unsaved && let Some(p) = s.path.clone().filter(|p| p.exists()) {
                let why = self.status.take();
                self.open_path_now(p);
                self.status = why;
                return;
            }
        } else if !unsaved && let Some(p) = &s.path && p.exists() {
            self.open_path(p.clone());
            return;
        }
        // 単体のレシピ（またはセットが開けなかったとき）: 自動保存の中身をそのファイルのものとして戻す
        if self.recipe != s.recipe {
            self.load_recipe_fresh(s.recipe, None);
        }
        self.path = s.path;
        self.dirty = s.dirty;
        if s.dirty {
            // 落ちている間にファイルが外で変わっていたら、保存のときに分かるようにする
            self.seen.extend(s.seen);
            // 戻した内容はまだ保存していない。比べる相手はファイルの内容
            self.saved = self.path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| Recipe::from_json_str(&t).ok());
            self.set_status(true, "前回の保存していない変更を戻しました（保存するまでファイルは前のままです）");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmon_core::recipe::Num;

    fn app() -> VectorMonApp {
        let r = Recipe::from_json_str(
            r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
                 "style": { "stroke": "currentColor", "fill": "none", "stroke_width": 2 },
                 "entities": [{ "id": "dot", "type": "circle", "cx": 12, "cy": 12, "r": 0.8 }] }"#,
        )
        .unwrap();
        VectorMonApp::with_state(crate::storage::Settings::default(), r)
    }

    /// テストごとの空のフォルダー（このテストが作った前回の残りだけを消す）。
    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vmon-app-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn radius(a: &VectorMonApp) -> f64 {
        a.ev.entities[0].as_ref().unwrap().value("r").unwrap()
    }
    fn set_radius(a: &mut VectorMonApp, v: f64) {
        a.edit(None, |r| r.entities[0].r = Some(Num::lit(v)));
    }
    fn file(p: &std::path::Path) -> Recipe {
        Recipe::from_json_str(&std::fs::read_to_string(p).unwrap()).unwrap()
    }
    /// 半径だけ違うレシピのファイルを作る。
    fn icon(d: &std::path::Path, name: &str, r: f64) -> PathBuf {
        let mut a = app();
        set_radius(&mut a, r);
        let p = d.join(name);
        std::fs::write(&p, a.recipe.to_json_pretty()).unwrap();
        p
    }

    #[test]
    fn unsaved_work_is_kept_until_confirmed() {
        let d = temp("leave");
        let (pa, pb) = (icon(&d, "a.json", 3.0), icon(&d, "b.json", 4.0));
        for to in [Leave::New, Leave::Sample(1), Leave::Open(pb.clone()), Leave::OpenSet(d.join("no.json"))] {
            let mut a = app();
            a.open_path(pa.clone());
            assert!(a.leave.is_none() && !a.dirty);
            set_radius(&mut a, 5.0);
            a.go(to.clone());
            assert_eq!(a.leave, Some(to.clone()), "確かめるまで移らない");
            assert_eq!((radius(&a), a.path.clone(), a.dirty), (5.0, Some(pa.clone()), true));
            // 保存できていないうちは「保存して続ける」でも移らない
            a.leave_saved();
            assert!(a.leave.is_none() && a.dirty);
            assert_eq!(radius(&a), 5.0);
        }
        // 保存してから移る
        let mut a = app();
        a.open_path(pa.clone());
        set_radius(&mut a, 5.0);
        a.open_path(pb.clone());
        a.save(false);
        a.leave_saved();
        assert_eq!((radius(&a), a.path.clone()), (4.0, Some(pb.clone())));
        assert_eq!(file(&pa).entities[0].r, Some(Num::lit(5.0)));
        // 開けないファイルなら、今の編集は残る
        set_radius(&mut a, 6.0);
        a.go_now(Leave::Open(d.join("none.json")));
        a.go_now(Leave::OpenSet(d.join("none.json")));
        assert_eq!((radius(&a), a.path.clone(), a.dirty), (6.0, Some(pb), true));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn going_back_to_the_saved_content_clears_the_unsaved_mark() {
        let d = temp("mark");
        let pa = icon(&d, "a.json", 3.0);
        let mut a = app();
        a.open_path(pa.clone());
        set_radius(&mut a, 5.0);
        assert!(a.dirty);
        a.undo();
        assert!(!a.dirty, "元に戻したら、ファイルと同じ");
        a.redo();
        assert!(a.dirty);
        // 保存したあとは、保存した内容が基準になる
        a.save(false);
        a.undo();
        assert!(a.dirty, "保存する前の内容はファイルと違う");
        a.redo();
        assert!(!a.dirty);
        // 落ちたあとに戻した内容は、ファイルと同じになるまで未保存
        set_radius(&mut a, 6.0);
        let mut b = app();
        b.start(Some(a.session()), None);
        assert!(b.dirty);
        set_radius(&mut b, 7.0);
        b.undo();
        assert!(b.dirty, "戻した時点の内容は、まだ保存していない");
        set_radius(&mut b, 5.0);
        assert!(!b.dirty);
        // 一度も保存していない内容は、戻しても未保存のまま
        a.go_now(Leave::New);
        a.saved = None;
        a.dirty = true;
        a.edit(None, |r| r.name = "x".into());
        a.undo();
        assert!(a.dirty);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn discarded_changes_do_not_come_back() {
        // まだファイルのないレシピ: 開いたときの内容に戻る
        let mut a = app();
        set_radius(&mut a, 5.0);
        let mut b = app();
        set_radius(&mut b, 7.0);
        b.start(Some(a.discarded_session()), None);
        assert_eq!((radius(&b), b.dirty), (0.8, false));
        // SVG の読み込みなど、どこにも保存していない内容を捨てたら、空になる
        a.saved = None;
        b.start(Some(a.discarded_session()), None);
        assert!(b.recipe.entities.is_empty() && !b.dirty);
        // ファイルがあれば、ファイルの内容になる
        let d = temp("discard");
        a.go_now(Leave::Open(icon(&d, "a.json", 3.0)));
        set_radius(&mut a, 5.0);
        b.start(Some(a.discarded_session()), None);
        assert_eq!((radius(&b), b.dirty), (3.0, false));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn unsaved_marks_in_a_set_follow_undo() {
        let d = temp("mark-set");
        let mut a = app();
        a.edit(None, |r| {
            r.parameters = serde_json::from_str(r#"{ "stroke_width": 2 }"#).unwrap();
            r.style.stroke_width = Some(Num::Expr("$stroke_width".into()));
        });
        std::fs::write(d.join("a.json"), a.recipe.to_json_pretty()).unwrap();
        let mut a = app();
        a.open_path(d.join("a.json"));
        a.create_set(d.join("set.json"));
        assert!(a.set.is_some() && !a.has_unsaved());
        let set_width = |a: &mut VectorMonApp, v: f64| {
            a.edit(None, |r| r.parameters.get_mut("stroke_width").unwrap().value = Num::lit(v));
        };
        // アイコンだけの変更
        set_radius(&mut a, 5.0);
        assert!(a.dirty && a.set.as_ref().unwrap().icon_dirty[0]);
        a.undo();
        assert!(!a.has_unsaved());
        // 共通の値の変更
        set_width(&mut a, 3.0);
        assert!(a.dirty && a.set.as_ref().unwrap().set_dirty);
        a.undo();
        assert!(!a.has_unsaved());
        // 保存したあとに戻すと未保存になり、保存するとファイルも戻る
        set_radius(&mut a, 5.0);
        set_width(&mut a, 3.0);
        a.save(false);
        assert!(!a.has_unsaved());
        a.undo();
        a.undo();
        assert!(a.dirty && a.set.as_ref().unwrap().set_dirty && a.set.as_ref().unwrap().icon_dirty[0]);
        a.save(false);
        assert_eq!(file(&d.join("a.json")).entities[0].r, Some(Num::lit(0.8)));
        // Undo の対象外の変更（セットの名前）は、図形を戻しても未保存のまま
        a.rename_set("別の名前");
        set_radius(&mut a, 5.0);
        a.undo();
        assert!(a.dirty && a.has_unsaved());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn undo_after_opening_never_reaches_the_previous_file() {
        let d = temp("undo");
        let (pa, pb) = (icon(&d, "a.json", 3.0), icon(&d, "b.json", 4.0));
        let mut a = app();
        a.open_path(pa);
        a.open_json_window();
        a.open_path(pb.clone());
        assert!(!a.history.can_undo());
        a.undo();
        a.save(false);
        assert_eq!(file(&pb).entities[0].r, Some(Num::lit(4.0)), "b が a の内容にならない");
        assert_eq!(Recipe::from_json_str(&a.json.text).unwrap(), a.recipe, "開いたままの JSON の窓も新しいほうになる");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn starting_with_a_file_keeps_recovered_work() {
        let d = temp("start");
        let (pa, pb) = (icon(&d, "a.json", 3.0), icon(&d, "b.json", 4.0));
        let mut old = app();
        old.open_path(pa.clone());
        set_radius(&mut old, 5.0);
        // 落ちたあと、別のファイルを指定して起動
        let mut a = app();
        a.start(Some(old.session()), Some(pb.clone()));
        assert_eq!((radius(&a), a.path.clone(), a.dirty), (5.0, Some(pa), true));
        assert_eq!(a.leave, Some(Leave::Open(pb.clone())));
        // 未保存の変更がなければ、そのまま開く
        old.save(false);
        let mut a = app();
        a.start(Some(old.session()), Some(pb));
        assert!(a.leave.is_none());
        assert_eq!(radius(&a), 4.0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// アイコン 3 個（半径 3・4・5）のセットを作って開く。
    fn set3(d: &std::path::Path, icons: &str) -> VectorMonApp {
        for (n, r) in [("a.json", 3.0), ("b.json", 4.0), ("c.json", 5.0)] {
            icon(d, n, r);
        }
        let p = d.join("set.json");
        std::fs::write(&p, format!(r#"{{ "format": "vector-mon/set", "version": 1, "name": "s", "icons": [{icons}] }}"#)).unwrap();
        let mut a = app();
        a.open_path(p);
        a
    }
    const ABC: &str = r#""a.json", "b.json", "c.json""#;
    fn r_of(p: PathBuf) -> f64 {
        match file(&p).entities[0].r {
            Some(Num::Lit(v)) => v,
            _ => panic!(),
        }
    }

    #[test]
    fn unsaved_icons_survive_a_lost_set_file() {
        for how in ["gone", "broken", "removed", "old"] {
            let d = temp(&format!("lost-{how}"));
            let mut a = set3(&d, ABC);
            set_radius(&mut a, 7.0);
            a.open_set_icon(1);
            set_radius(&mut a, 8.0);
            a.open_set_icon(2);
            // 自動保存のファイルに書いて読んだもの
            let mut s: storage::Session = serde_json::from_str(&serde_json::to_string(&a.session()).unwrap()).unwrap();
            let set = d.join("set.json");
            match how {
                "gone" => std::fs::remove_file(&set).unwrap(),
                "broken" => std::fs::write(&set, "{ こわれ").unwrap(),
                "removed" => std::fs::write(&set, r#"{ "format": "vector-mon/set", "version": 1, "icons": ["b.json"] }"#).unwrap(),
                // 前の版の自動保存には、セットの控えも印もない
                _ => {
                    std::fs::remove_file(&set).unwrap();
                    s.set.as_mut().unwrap().base = None;
                    s.seen.clear();
                }
            }
            let mut b = app();
            b.start(Some(s), None);
            assert!(b.has_unsaved() && !b.status.as_ref().unwrap().0, "{how}");
            assert_eq!(b.session().set.unwrap().icons.len(), 2, "{how}: 次の自動保存にも残る");
            b.save(false);
            if how == "broken" {
                assert!(b.conflict.is_some() && std::fs::read_to_string(&set).unwrap().contains("こわれ"));
                b.conflict_overwrite();
            }
            assert!(b.conflict.is_none() && !b.has_unsaved(), "{how}: {:?}", b.status);
            assert_eq!((r_of(d.join("a.json")), r_of(d.join("b.json"))), (7.0, 8.0), "{how}");
            let mut c = app();
            c.open_path(set);
            assert_eq!(c.set.as_ref().unwrap().icons.len(), if matches!(how, "gone" | "broken") { 3 } else { 2 }, "{how}");
            std::fs::remove_dir_all(&d).unwrap();
        }
    }

    #[test]
    fn unsaved_set_with_a_new_icon_is_restored() {
        let d = temp("restore-added");
        let mut a = set3(&d, r#""a.json", "b.json""#);
        a.add_icon(d.join("c.json"));
        set_radius(&mut a, 9.0);
        let mut b = app();
        b.start(Some(a.session()), None);
        let st = b.set.as_ref().unwrap();
        assert_eq!((st.icons.len(), st.set.icons.len(), st.current), (3, 3, Some(2)));
        assert_eq!(radius(&b), 9.0);
        b.save(false);
        assert_eq!(r_of(d.join("c.json")), 9.0);
        // 変更のない自動保存で、セットのファイルがない: アイコンだけをファイルから開く
        let s = b.session();
        std::fs::remove_file(d.join("set.json")).unwrap();
        let mut c = app();
        c.start(Some(s), None);
        assert!(c.set.is_none() && !c.has_unsaved() && !c.status.as_ref().unwrap().0);
        assert_eq!(c.path, Some(d.join("c.json")));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn files_changed_outside_are_not_overwritten_silently() {
        let d = temp("outside");
        let p = icon(&d, "a.json", 3.0);
        let mut a = app();
        a.open_path(p.clone());
        set_radius(&mut a, 7.0);
        // 時刻だけ変わって中身が同じなら、確かめない
        icon(&d, "a.json", 3.0);
        a.save(false);
        assert!(a.conflict.is_none());
        set_radius(&mut a, 7.5);
        icon(&d, "a.json", 9.0);
        a.save(false);
        assert_eq!(a.conflict.as_ref().unwrap().files.as_slice(), std::slice::from_ref(&p));
        assert_eq!((r_of(p.clone()), a.has_unsaved()), (9.0, true));
        a.conflict_cancel();
        a.save(false);
        assert!(a.conflict.is_some(), "やめても、次の保存でまた確かめる");
        a.conflict_reload();
        assert_eq!((radius(&a), a.has_unsaved(), a.conflict.is_some()), (9.0, false, false));
        // 落ちている間に変わった場合も、戻したあとの保存で確かめる
        set_radius(&mut a, 6.0);
        let s = a.session();
        icon(&d, "a.json", 9.5);
        let mut b = app();
        b.start(Some(s), None);
        // 「保存して続ける」は、答えが出るまで待ってから移る
        b.go(Leave::New);
        b.save(false);
        b.leave_saved();
        assert!(b.conflict.is_some() && b.leave.is_some());
        b.conflict_overwrite();
        assert!(b.leave.is_none() && b.path.is_none());
        assert_eq!(r_of(p.clone()), 6.0);
        // 消えたファイルは、そのまま作り直す
        a.open_path_now(p.clone());
        set_radius(&mut a, 5.0);
        std::fs::remove_file(&p).unwrap();
        a.save(false);
        assert_eq!((r_of(p), a.has_unsaved()), (5.0, false));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn set_files_changed_outside_ask_before_writing_anything() {
        let d = temp("outside-set");
        let mut a = set3(&d, ABC);
        set_radius(&mut a, 7.0);
        a.open_set_icon(1);
        set_radius(&mut a, 8.0);
        icon(&d, "b.json", 1.5);
        // 変更していないアイコンが外で変わっても、関係ない
        icon(&d, "c.json", 1.75);
        a.save(false);
        assert_eq!(a.conflict.as_ref().unwrap().files, [d.join("b.json")]);
        assert_eq!((r_of(d.join("a.json")), r_of(d.join("b.json"))), (3.0, 1.5), "1 つも書かない");
        a.conflict_overwrite();
        assert!(!a.has_unsaved());
        assert_eq!((r_of(d.join("a.json")), r_of(d.join("b.json")), r_of(d.join("c.json"))), (7.0, 8.0, 1.75));
        // 外で一覧に足されたアイコンを消さない。読み直すと足されたものが見える
        a.rename_set("別名");
        std::fs::write(d.join("set.json"), r#"{ "format": "vector-mon/set", "version": 1, "icons": ["c.json", "b.json", "a.json", "d.json"] }"#).unwrap();
        a.save(false);
        assert!(a.conflict.is_some());
        a.conflict_reload();
        assert_eq!(a.set.as_ref().unwrap().icons.len(), 4);
        assert_eq!((radius(&a), a.has_unsaved()), (8.0, false), "同じアイコンを開いたまま");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_same_icon_twice_in_a_set_is_opened_once() {
        let d = temp("twice");
        let mut a = set3(&d, r#""a.json", "b.json", "./A.json""#);
        assert_eq!(a.set.as_ref().unwrap().icons.len(), if cfg!(windows) { 2 } else { 3 });
        assert!(!a.has_unsaved(), "開いただけでは未保存にしない");
        set_radius(&mut a, 7.0);
        a.save(false);
        assert_eq!(r_of(d.join("a.json")), 7.0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[derive(Debug)]
    struct Dropped(PathBuf);
    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &std::path::Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|e| e.to_string())
        }
    }
    fn drop_on(a: &mut VectorMonApp, files: &[PathBuf]) {
        let ctx = egui::Context::default();
        for frame in 0..3 {
            let mut input = egui::RawInput::default();
            match frame {
                0 => input.hovered_files.push(egui::HoveredFile { path: Some(files[0].clone()), ..Default::default() }),
                1 => input.dropped_files = files.iter().map(|f| std::sync::Arc::new(Dropped(f.clone())) as _).collect(),
                _ => {}
            }
            let mut out = ctx.run_ui(input, |_| a.dropped_files(&ctx));
            out.textures_delta.clear();
        }
    }

    #[test]
    fn dropped_files_open_like_the_open_menu() {
        let d = temp("drop");
        let (pa, pb) = (icon(&d, "a.json", 3.0), icon(&d, "b.JSON", 4.0));
        let mut a = app();
        drop_on(&mut a, &[pa.clone(), pb.clone()]);
        assert_eq!((radius(&a), a.path.clone()), (3.0, Some(pa.clone())));
        assert!(a.status.as_ref().unwrap().1.contains("最初のファイルだけ"));
        set_radius(&mut a, 5.0);
        // 開けない種類では、確認も出さない
        drop_on(&mut a, &[d.join("photo.png")]);
        assert!(a.leave.is_none() && !a.status.as_ref().unwrap().0);
        drop_on(&mut a, std::slice::from_ref(&pb));
        assert_eq!((radius(&a), a.leave.clone()), (5.0, Some(Leave::Open(pb.clone()))), "未保存なら確かめる");
        a.go_now(Leave::Open(pb.clone()));
        assert_eq!(a.settings.recent, [pb.clone(), pa.clone()]);
        // 最近使ったファイル: ないものは外す
        std::fs::remove_file(&pa).unwrap();
        a.open_recent(pa);
        assert_eq!((a.path.clone(), a.settings.recent.clone()), (Some(pb.clone()), vec![pb]));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn makes_a_set_and_icons_from_the_screen() {
        let d = temp("newset");
        let mut a = VectorMonApp::with_state(crate::storage::Settings::default(), Recipe::default());
        let set = d.join("my-set.json");
        a.create_set(set.clone());
        assert!(a.set.is_none() && !set.exists(), "未保存のレシピからは作らない");
        let first = d.join("first.json");
        std::fs::write(&first, a.recipe.to_json_pretty()).unwrap();
        a.open_path(first.clone());
        a.create_set(first.clone());
        assert!(a.set.is_none(), "あるファイルは上書きしない");
        assert_eq!(file(&first), Recipe::default());
        a.create_set(set.clone());
        let st = a.set.as_ref().unwrap();
        assert_eq!((st.set.name.as_str(), &st.set.icons[..], st.current), ("my-set", &["first.json".to_string()][..], Some(0)));
        assert!(st.set.has_param("stroke_width") && st.set.has_param("padding"));
        assert!(!a.has_unsaved());
        a.edit(None, |r| r.parameters.get_mut("padding").unwrap().value = Num::lit(3.0));
        assert_eq!(a.ev.padding, 3.0, "新しいレシピの余白は、共通の padding で変わる");

        // 共通の値を足してから、新しいアイコンを作る
        a.edit(None, |r| {
            let mut p = r.parameters.0[0].clone();
            p.name = "gap".into();
            r.parameters.0.push(p);
            r.canvas.width = Num::lit(16.0);
        });
        a.set_param_shared("gap", true);
        let second = d.join("second.json");
        a.new_icon(second.clone());
        assert_eq!((a.path.clone(), a.recipe.name.as_str()), (Some(second.clone()), "second"));
        assert!(a.recipe.parameters.get("gap").is_some());
        assert_eq!(a.recipe.canvas.width, Num::lit(16.0));
        a.edit(None, |r| r.parameters.get_mut("stroke_width").unwrap().value = Num::lit(1.5));
        a.rename_set("わたしのセット");
        // 同じファイルは 2 つ入らない・既にあるファイルは空にしない
        a.new_icon(first.clone());
        a.add_icon(first.clone());
        assert_eq!(a.set.as_ref().unwrap().icons.len(), 2);
        assert_eq!(a.path.clone(), Some(first.clone()));
        a.save(false);
        assert!(!a.has_unsaved());

        // 開き直しても同じ。閉じるとファイルの内容の単体のレシピになる
        a.open_set(set.clone());
        let st = a.set.as_ref().unwrap();
        assert_eq!((st.set.name.as_str(), st.icons.len()), ("わたしのセット", 2));
        assert_eq!(a.recipe.parameters.get("stroke_width").unwrap().value, Num::lit(1.5), "共通の値が 1 個目にも届く");
        a.edit(None, |r| r.name = "捨てる".into());
        a.close_set();
        assert_eq!(a.leave, Some(Leave::CloseSet));
        a.go_now(Leave::CloseSet);
        assert!(a.set.is_none() && !a.has_unsaved());
        assert_eq!(a.recipe, file(&first));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_set_without_icons_does_not_swallow_drawings() {
        let d = temp("empty");
        let set = d.join("s.json");
        std::fs::write(&set, vmon_core::set::IconSet::default().to_json_pretty()).unwrap();
        let mut a = app();
        a.open_set(set);
        assert_eq!(a.recipe, Recipe::default(), "前のレシピは残さない");
        a.edit(None, |r| r.name = "x".into());
        a.save(false);
        assert!(a.dirty, "書く先がないので、保存したことにしない");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn new_windows_and_name_fields_draw() {
        let tables = super::super::windows::key_tables();
        assert_eq!(tables.len(), 3, "使い方のキーの章の表");
        assert!(tables.iter().all(|t| t.len() >= 3));
        assert!(tables.iter().flatten().flatten().all(|c| !c.is_empty() && !c.contains(['[', '*', '`'])), "窓にそのまま出せる文だけ");
        let mut a = app();
        a.dirty = true;
        a.go(Leave::New);
        a.keys_open = true;
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                a.menu_bar(ui, &ctx);
                crate::panels::left_panel(&mut a, ui, &ctx);
                a.leave_window(&ctx);
                a.keys_window(&ctx);
            });
            out.textures_delta.clear();
        }
        assert!(a.keys_open && a.leave.is_some());
    }

    #[test]
    fn light_looks_check_never_waits() {
        let mut a = app();
        assert_eq!(a.looks().0.issues.len(), 1, "r 0.8 は団子");
        // 前回が軽かったことにする（実際の時間は、ほかの処理で混んでいると延びる）
        a.looks_cache.as_mut().unwrap().2 = Duration::ZERO;
        a.edit(None, |r| r.entities[0].r = Some(Num::lit(5.0)));
        let (rep, stale) = a.looks();
        assert!(!stale, "軽いレシピは編集の直後でもすぐ作り直す");
        assert!(rep.issues.is_empty());
    }

    #[test]
    fn slow_looks_check_waits_while_editing() {
        let mut a = app();
        a.looks();
        // 前回が重かったことにする
        a.looks_cache.as_mut().unwrap().2 = LOOKS_SLOW * 2;
        a.edit(None, |r| r.entities[0].r = Some(Num::lit(5.0)));
        let (rep, stale) = a.looks();
        assert!(stale);
        assert_eq!(rep.issues.len(), 1, "前の結果のまま");
        std::thread::sleep(RANGES_WAIT + Duration::from_millis(50));
        let (rep, stale) = a.looks();
        assert!(!stale);
        assert!(rep.issues.is_empty());
    }
}
