//! 別に開くウィンドウ（閉じる確認・レシピ JSON・文字をパスにする・AI・取り込みの確認・SVG の読み込み）。

use super::*;

impl VectorMonApp {
    /// 閉じる前の確認の窓。
    pub(crate) fn close_window(&mut self, ctx: &egui::Context) {
        // 上書きの確認が出ている間は、そちらに答えてもらう
        if !self.close_dialog || self.conflict.is_some() {
            return;
        }
        let mut close = false;
        let mut cancel = false;
        egui::Window::new("保存していない変更があります")
            .collapsible(false)
            .resizable(false)
            // 開いているほかの窓に隠れないように、いちばん手前に出す
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(self.unsaved_text());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("保存して閉じる").clicked() {
                        self.save(false);
                        close = !self.has_unsaved();
                        if let Some(c) = &mut self.conflict {
                            c.close = true;
                        } else if !close {
                            cancel = true;
                        }
                    }
                    if ui.button("保存せずに閉じる").on_hover_text("変更は捨てます（次に開くときはファイルの内容になります）").clicked() {
                        close = true;
                        storage::save_session(&self.discarded_session());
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

    /// 何が未保存かの説明。
    fn unsaved_text(&self) -> String {
        let Some(st) = &self.set else { return "開いているレシピに、保存していない変更があります。".into() };
        let n = st.icon_dirty.iter().filter(|d| **d).count();
        let mut parts = Vec::new();
        if n > 0 {
            parts.push(format!("アイコン {n} 個"));
        }
        if st.set_dirty {
            parts.push("共通の値や一覧".to_string());
        }
        if parts.is_empty() {
            return "開いている図形に、保存していない変更があります。".into();
        }
        format!("セットの{}に、保存していない変更があります。", parts.join("と"))
    }

    /// 別のものを開く前の確認の窓。
    pub(crate) fn leave_window(&mut self, ctx: &egui::Context) {
        let Some(to) = self.leave.clone().filter(|_| self.conflict.is_none()) else { return };
        egui::Window::new("別のものを開く前に")
            .collapsible(false)
            .resizable(false)
            // 開いているほかの窓に隠れないように、いちばん手前に出す
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(self.unsaved_text());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("保存して続ける").clicked() {
                        self.save(false);
                        self.leave_saved();
                    }
                    if ui.button("保存せずに続ける").on_hover_text("変更は捨てます（元に戻せません）").clicked() {
                        self.leave = None;
                        self.go_now(to);
                    }
                    if ui.button("やめる").clicked() {
                        self.leave = None;
                    }
                });
            });
    }

    /// 「保存して続ける」の続き。保存先を選ばなかった・書けなかったときは、移らずに残る。
    /// 上書きの確認が出たら、答えが出るまで待つ。
    pub(crate) fn leave_saved(&mut self) {
        if self.conflict.is_some() {
            return;
        }
        if let Some(to) = self.leave.take()
            && !self.has_unsaved()
        {
            self.go_now(to);
        }
    }

    /// 保存しようとしたファイルが、このアプリの外で変わっていたときの確認の窓。
    pub(crate) fn conflict_window(&mut self, ctx: &egui::Context) {
        let Some(c) = &self.conflict else { return };
        let names: Vec<String> = c.files.iter().map(|p| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned()).collect();
        let close = c.close;
        egui::Window::new("ファイルが外で変わっています")
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("開いたあとに、ほかのアプリなどが次のファイルを書き換えました。まだ保存していません。");
                for n in names.iter().take(5) {
                    ui.label(RichText::new(format!("・{n}")).strong());
                }
                if names.len() > 5 {
                    ui.label(format!("ほか {} 個", names.len() - 5));
                }
                ui.label("両方を残したいときは「やめる」を押し、「名前を付けて保存...」で今の図形を別のファイルにしてください。");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("上書きする").on_hover_text("外での変更は消え、このアプリの内容になります").clicked() {
                        self.conflict_overwrite();
                        if close && !self.has_unsaved() {
                            self.close_dialog = false;
                            self.allow_close = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    let what = if self.set.is_some() { "セット全体を読み直します。どのアイコンも、保存していない変更は捨てます" } else { "ファイルの内容にします。保存していない変更は捨てます" };
                    if ui.button("読み直す").on_hover_text(format!("{what}（元に戻せません）")).clicked() {
                        self.conflict_reload();
                    }
                    if ui.button("やめる").clicked() {
                        self.conflict_cancel();
                    }
                });
            });
    }

    /// キーとマウスの一覧の窓。中身は使い方（docs/manual.md）の章をそのまま使う。
    pub(crate) fn keys_window(&mut self, ctx: &egui::Context) {
        if !self.keys_open {
            return;
        }
        let mut open = true;
        egui::Window::new("キーとマウスの一覧").open(&mut open).default_pos([420.0, 80.0]).resizable(false).show(ctx, |ui| {
            for (k, table) in key_tables().iter().enumerate() {
                if k > 0 {
                    ui.separator();
                }
                egui::Grid::new(("keys", k)).num_columns(2).spacing([24.0, 5.0]).show(ui, |ui| {
                    for (row, [key, what]) in table.iter().enumerate() {
                        if row == 0 {
                            ui.label(RichText::new(key).color(COLOR_DIM).small());
                            ui.label(RichText::new(what).color(COLOR_DIM).small());
                        } else {
                            ui.label(RichText::new(key).strong());
                            ui.label(what);
                        }
                        ui.end_row();
                    }
                });
            }
        });
        self.keys_open = open;
    }

    pub fn open_json_window(&mut self) {
        self.json.open = true;
        self.json.text = self.recipe.to_json_pretty();
        self.json.message = None;
    }

    pub(crate) fn json_window(&mut self, ctx: &egui::Context) {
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

    /// 「文字をパスにする」のウィンドウ: 文字・フォント・大きさ・位置を決めて、パスとして足す。
    pub(crate) fn text_path_window(&mut self, ctx: &egui::Context) {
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
                    let mut d = crate::dialog::file_dialog().add_filter("フォント", &["ttf", "otf", "ttc", "otc"]);
                    // （C:\Windows\Fonts は選択画面で中が見えないことがあるので、初めは決めない）
                    if let Some(dir) = self.settings.text_font.as_ref().and_then(|p| p.parent()) {
                        d = d.set_directory(dir);
                    }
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
            ui.checkbox(&mut w.kerning, "字詰め（フォントの kern 表）")
                .on_hover_text("フォントの kern 表にある字の組（AV・To など）の間を詰めます。kern 表のないフォント（GPOS だけのもの）では詰めません");
            ui.label(
                egui::RichText::new("文字の形を節点と曲線のパスにします（文字としては残りません）。字詰めは kern 表だけで、GPOS の字詰めと合字は使いません。フォントを輪郭にして配ってよいかは、フォントごとの使用条件を確かめてください。")
                    .color(COLOR_DIM)
                    .small(),
            );
            if ui.add_enabled(self.settings.text_font.is_some(), egui::Button::new("パスにして足す")).clicked() {
                add = true;
            }
        });
        if add {
            match self.settings.text_font.clone().map(std::fs::read) {
                Some(Ok(data)) => self.add_text_path(&data, &w.text, w.size, w.x, w.y, w.kerning),
                Some(Err(e)) => self.set_status(false, format!("フォントを読めません: {e}")),
                None => {}
            }
        }
        if open {
            self.text_window = Some(w);
        }
    }

    /// 文字をパスにして足し、選ぶ。
    pub fn add_text_path(&mut self, font: &[u8], text: &str, size: f64, x: f64, y: f64, kerning: bool) {
        let id = self.recipe.fresh_id("text");
        match vmon_core::text::text_to_path(font, text, x, y, size, kerning, id.clone()) {
            Ok(t) => {
                let n = t.entity.paths.as_ref().map_or(0, Vec::len);
                self.edit(None, |r| r.entities.push(t.entity));
                self.set_selection(&[self.recipe.entities.len() - 1], None);
                let mut msg = format!("文字をパス「{id}」にしました（部分 {n}{}）", if t.kerned > 0 { format!("・字詰め {} 組", t.kerned) } else { String::new() });
                if kerning && !t.has_kern {
                    msg.push_str("。このフォントには kern 表がないので、字詰めはしていません");
                }
                if !t.missing.is_empty() {
                    msg.push_str(&format!("。このフォントにない文字は飛ばしました: {}", t.missing.iter().collect::<String>()));
                }
                self.set_status(t.missing.is_empty(), msg);
            }
            Err(m) => self.set_status(false, m),
        }
    }

    /// AI への修正依頼文を作るウィンドウ。アプリが見つけた問題と今のレシピに、人の依頼を添える。
    pub(crate) fn ai_request_window(&mut self, ctx: &egui::Context) {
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

    pub(crate) fn review_window(&mut self, ctx: &egui::Context) {
        // 前後比較の絵は、印が変わったときだけ作り直す
        if let Some(rv) = self.review.as_ref()
            && rv.pics.as_ref().is_none_or(|p| p.accept != rv.accept)
        {
            let px = (REVIEW_PIC * ctx.pixels_per_point()).round().clamp(32.0, 1024.0) as u32;
            let (b, a, d, summary) = rv.preview(&self.recipe, &self.ev, px);
            let tex = |name: &str, (data, size): Rgba| {
                ctx.load_texture(name, egui::ColorImage::from_rgba_premultiplied(size, &data), egui::TextureOptions::LINEAR)
            };
            let pics = ReviewPics {
                accept: rv.accept.clone(),
                before: tex("review_before", b),
                after: tex("review_after", a),
                diff: d.map(|d| tex("review_diff", d)),
                summary,
            };
            self.review.as_mut().unwrap().pics = Some(pics);
        }
        let Some(rv) = self.review.as_mut() else { return };
        let mut open = true;
        let mut action: Option<&str> = None;
        egui::Window::new("AI の返答を取り込む")
            .open(&mut open)
            .default_size([560.0, 640.0])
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
                egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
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
                ui.separator();
                if let Some(p) = &rv.pics {
                    review_pics(ui, p);
                }
                ui.separator();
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
        if rv.pics.as_ref().is_some_and(|p| p.accept != rv.accept) {
            ctx.request_repaint();
        }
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

    pub(crate) fn import_notes_window(&mut self, ctx: &egui::Context) {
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

/// 前後比較の絵の大きさ（長辺、画面の単位）。
const REVIEW_PIC: f32 = 144.0;

/// 取り込む前・後・違いの絵を並べ、数の要約を添える。
fn review_pics(ui: &mut egui::Ui, p: &ReviewPics) {
    use vmon_core::render::{DIFF_ADDED, DIFF_RECOLORED, DIFF_REMOVED};
    let rgb = |c: [u8; 3]| egui::Color32::from_rgb(c[0], c[1], c[2]);
    let paper = egui::Color32::from_rgb(BG_LIGHT[0], BG_LIGHT[1], BG_LIGHT[2]);
    let pic = |ui: &mut egui::Ui, title: &str, tex: &egui::TextureHandle| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title).strong());
            let size = tex.resolution_vec2() / tex.resolution_vec2().max_elem() * REVIEW_PIC;
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            ui.painter().rect_filled(rect, 0.0, paper);
            ui.painter().image(tex.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, egui::Color32::from_gray(110)), egui::StrokeKind::Outside);
        });
    };
    ui.horizontal_top(|ui| {
        pic(ui, "今", &p.before);
        pic(ui, "取り込んだ後", &p.after);
        if let Some(d) = &p.diff {
            pic(ui, "違い", d);
        }
    });
    let s = &p.summary;
    ui.horizontal_wrapped(|ui| {
        match s.changed {
            Some((0, _)) => {
                ui.label("見た目は変わりません");
            }
            Some((n, total)) => {
                ui.label(format!("違う画素 {:.1}%", n as f64 * 100.0 / total.max(1) as f64));
                ui.colored_label(rgb(DIFF_REMOVED), "■ 消える");
                ui.colored_label(rgb(DIFF_ADDED), "■ 増える");
                ui.colored_label(rgb(DIFF_RECOLORED), "■ 色が変わる");
            }
            None => {
                ui.label("キャンバスの大きさが変わるので、違いの絵は出しません");
            }
        }
    });
    let count = |label: &str, (before, after): (usize, usize)| {
        let text = if before == after { format!("{label} {after}") } else { format!("{label} {before} → {after}") };
        (text, after > before, after < before)
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("取り込んだ後:").color(COLOR_DIM));
        for (text, worse, better) in [count("エラー", s.errors), count("満たしていない拘束", s.violated)] {
            let col = if worse { COLOR_BAD } else if better { COLOR_OK } else { COLOR_DIM };
            ui.colored_label(col, text);
        }
    });
}

/// 使い方の「キーとマウスの一覧」の章の表（1 行目は見出し）。
pub(crate) fn key_tables() -> Vec<Vec<[String; 2]>> {
    let chapter = MANUAL.lines().map(str::trim).skip_while(|l| !(l.starts_with("## ") && l.ends_with("キーとマウスの一覧"))).skip(1).take_while(|l| !l.starts_with("## "));
    let mut out: Vec<Vec<[String; 2]>> = Vec::new();
    let mut in_table = false;
    for l in chapter {
        let Some(row) = l.strip_prefix('|').and_then(|l| l.strip_suffix('|')) else {
            in_table = false;
            continue;
        };
        if row.starts_with("---") {
            continue;
        }
        if !in_table {
            out.push(Vec::new());
            in_table = true;
        }
        if let Some((a, b)) = row.split_once('|') {
            out.last_mut().unwrap().push([a.trim().to_string(), b.trim().to_string()]);
        }
    }
    out
}
