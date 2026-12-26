//! 色とスタイルの編集: パレット（名前付きの色）、既定のスタイル、図形ごとのスタイル。

use eframe::egui::{self, Color32, RichText};
use vmon_core::eval::{Paint, parse_hex, parse_named_paint};
use vmon_core::recipe::{Num, Recipe, Style};

use crate::app::{FG_ON_DARK, VectorMonApp};
use crate::widgets::{COLOR_BAD, COLOR_DIM, COLOR_SET, COLOR_WARN, NumEdit, NumField, text_field};

#[derive(Clone, Copy, PartialEq)]
pub enum StyleTarget {
    /// レシピ全体の既定（recipe.style）。
    Default,
    Entity(usize),
}

fn style_of(r: &Recipe, t: StyleTarget) -> Option<&Style> {
    match t {
        StyleTarget::Default => Some(&r.style),
        StyleTarget::Entity(i) => r.entities.get(i).map(|e| &e.style),
    }
}

fn style_mut(r: &mut Recipe, t: StyleTarget) -> &mut Style {
    match t {
        StyleTarget::Default => &mut r.style,
        StyleTarget::Entity(i) => &mut r.entities[i].style,
    }
}

fn to_c32(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

fn hex_of(c: Color32) -> String {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    if a == 255 { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("#{r:02x}{g:02x}{b:02x}{a:02x}") }
}

/// 色の見本（currentColor は前景色、none は斜線）。
fn swatch(ui: &mut egui::Ui, p: Option<Paint>) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, Color32::from_gray(60));
    match p {
        Some(Paint::Rgba(c)) => {
            painter.rect_filled(rect.shrink(2.0), 2.0, to_c32(c));
        }
        Some(Paint::Current) => {
            painter.rect_filled(rect.shrink(2.0), 2.0, to_c32(FG_ON_DARK));
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, "c", egui::FontId::monospace(10.0), Color32::BLACK);
        }
        Some(Paint::None) => {
            painter.line_segment([rect.left_bottom(), rect.right_top()], egui::Stroke::new(1.5, COLOR_BAD));
        }
        None => {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, "?", egui::FontId::monospace(11.0), COLOR_BAD);
        }
    }
    resp
}

/// 色の欄: 見本、選択肢（既定・currentColor・none・パレットの名前）、色選び、文字入力。
/// 変更があれば新しい値（None は「既定」＝空欄）を返す。
fn paint_row(ui: &mut egui::Ui, recipe: &Recipe, id: (&str, usize, &str), cur: Option<&str>, allow_default: bool) -> Option<Option<String>> {
    let mut out: Option<Option<String>> = None;
    ui.horizontal(|ui| {
        let resolved = cur.map(|c| parse_named_paint(recipe, c).ok());
        swatch(ui, resolved.flatten().or(if cur.is_none() { Some(Paint::Current) } else { None }))
            .on_hover_text(cur.unwrap_or("既定"));
        let label = cur.unwrap_or("既定").to_string();
        egui::ComboBox::from_id_salt(("paint", id.0, id.1, id.2))
            .selected_text(RichText::new(label).monospace())
            .width(110.0)
            .show_ui(ui, |ui| {
                if allow_default && ui.selectable_label(cur.is_none(), "既定").clicked() {
                    out = Some(None);
                }
                for v in ["currentColor", "none"] {
                    if ui.selectable_label(cur == Some(v), v).clicked() {
                        out = Some(Some(v.into()));
                    }
                }
                if !recipe.colors.is_empty() {
                    ui.separator();
                }
                for (name, val) in &recipe.colors {
                    let key = format!("${name}");
                    let selected = cur == Some(key.as_str());
                    ui.horizontal(|ui| {
                        swatch(ui, Paint::parse(val).ok());
                        if ui.selectable_label(selected, &key).clicked() {
                            out = Some(Some(key.clone()));
                        }
                    });
                }
            });
        // 直接の色（#rrggbb）なら色選びで変えられる
        if let Some(c) = cur.and_then(parse_hex) {
            let mut c32 = to_c32(c);
            if egui::color_picker::color_edit_button_srgba(ui, &mut c32, egui::color_picker::Alpha::OnlyBlend).changed() {
                out = Some(Some(hex_of(c32)));
            }
        } else if ui.small_button("色…").on_hover_text("#rrggbb の固定色にする（あとで色選びで変えられます）").clicked() {
            out = Some(Some("#2563eb".into()));
        }
        if let Some(s) = text_field(ui, ("paint_text", id.0, id.1, id.2), cur.unwrap_or(""), 90.0, "#rrggbb") {
            let t = s.trim();
            out = Some((!t.is_empty()).then(|| t.to_string()));
        }
    });
    out
}

/// スタイルの欄（色・線幅・端・角・不透明度）。図形のときは空欄＝既定。
pub fn style_grid(app: &mut VectorMonApp, ui: &mut egui::Ui, t: StyleTarget) {
    let Some(st) = style_of(&app.recipe, t).cloned() else { return };
    let idx = match t {
        StyleTarget::Default => usize::MAX,
        StyleTarget::Entity(i) => i,
    };
    let allow_default = t != StyleTarget::Default;
    egui::Grid::new(("style_grid", idx)).num_columns(2).show(ui, |ui| {
        for label in ["stroke", "fill"] {
            ui.label(if label == "stroke" { "線の色" } else { "塗りの色" });
            let cur = if label == "stroke" { st.stroke.clone() } else { st.fill.clone() };
            if let Some(v) = paint_row(ui, &app.recipe, ("st", idx, label), cur.as_deref(), allow_default) {
                app.edit(None, |r| {
                    let s = style_mut(r, t);
                    if label == "stroke" { s.stroke = v } else { s.fill = v }
                });
            }
            ui.end_row();
        }
        ui.label("線幅");
        let cur = st.stroke_width.clone().unwrap_or(Num::Expr(String::new()));
        let f = NumField::new(ui, ("st_sw", idx), &cur, 110.0).step(Some(0.25)).range(Some(0.0), None).allow_empty();
        if let Some(NumEdit { value, gesture }) = f.show(ui) {
            let v = match value {
                Num::Expr(s) if s.trim().is_empty() => None,
                n => Some(n),
            };
            let key = format!("style-sw-{idx}");
            app.edit(gesture.then_some(key.as_str()), |r| style_mut(r, t).stroke_width = v);
        }
        ui.end_row();
        ui.label("不透明度");
        let cur = st.opacity.clone().unwrap_or(Num::Expr(String::new()));
        let f = NumField::new(ui, ("st_op", idx), &cur, 110.0).step(Some(0.1)).range(Some(0.0), Some(1.0)).allow_empty();
        if let Some(NumEdit { value, gesture }) = f.show(ui) {
            let v = match value {
                Num::Expr(s) if s.trim().is_empty() => None,
                n => Some(n),
            };
            let key = format!("style-op-{idx}");
            app.edit(gesture.then_some(key.as_str()), |r| style_mut(r, t).opacity = v);
        }
        ui.end_row();
        for (label, name, opts) in [("端", "cap", ["butt", "round", "square"]), ("角", "join", ["miter", "round", "bevel"])] {
            ui.label(label);
            let cur = if name == "cap" { st.cap.clone() } else { st.join.clone() };
            let mut pick: Option<Option<String>> = None;
            egui::ComboBox::from_id_salt(("st_enum", idx, name))
                .selected_text(cur.clone().unwrap_or_else(|| "既定".into()))
                .width(110.0)
                .show_ui(ui, |ui| {
                    if allow_default && ui.selectable_label(cur.is_none(), "既定").clicked() {
                        pick = Some(None);
                    }
                    for o in opts {
                        if ui.selectable_label(cur.as_deref() == Some(o), o).clicked() {
                            pick = Some(Some(o.into()));
                        }
                    }
                });
            if let Some(v) = pick {
                app.edit(None, |r| {
                    let s = style_mut(r, t);
                    if name == "cap" { s.cap = v } else { s.join = v }
                });
            }
            ui.end_row();
        }
    });
}

/// パレット（名前付きの色）。`$名前` で線・塗り・背景に使う。セットの共通色には印を付ける。
pub fn palette_section(app: &mut VectorMonApp, ui: &mut egui::Ui) {
    ui.label(
        RichText::new("名前を付けた色は、線・塗り・背景で $名前 として使えます。基本は currentColor（文字色に従う）がおすすめです。")
            .color(COLOR_DIM)
            .small(),
    );
    let entries: Vec<(String, String)> = app.recipe.colors.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut remove: Option<String> = None;
    let mut share: Option<(String, bool)> = None;
    for (name, val) in &entries {
        let shared = app.set.as_ref().is_some_and(|s| s.set.colors.contains_key(name));
        let used = app.recipe.to_json_pretty().matches(&format!("\"${name}\"")).count();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("${name}")).monospace().strong());
            if let Some(c) = parse_hex(val) {
                let mut c32 = to_c32(c);
                if egui::color_picker::color_edit_button_srgba(ui, &mut c32, egui::color_picker::Alpha::OnlyBlend).changed() {
                    let (n, v) = (name.clone(), hex_of(c32));
                    let key = format!("color-{n}");
                    app.edit(Some(&key), |r| {
                        r.colors.insert(n, v);
                    });
                }
            } else {
                swatch(ui, Paint::parse(val).ok());
            }
            if let Some(s) = text_field(ui, ("color_val", name.as_str()), val, 90.0, "#rrggbb") {
                let n = name.clone();
                app.edit(None, |r| {
                    r.colors.insert(n, s.trim().to_string());
                });
            }
            if shared {
                ui.label(RichText::new("セット").color(COLOR_SET).small())
                    .on_hover_text("セット共通の色。変えると、この色を使うセットの全アイコンに反映されます");
                if ui.small_button("個別に").clicked() {
                    share = Some((name.clone(), false));
                }
            } else {
                if app.set.is_some() && ui.small_button("共通に").on_hover_text("この色をセット共通にする").clicked() {
                    share = Some((name.clone(), true));
                }
                if ui.small_button("×").on_hover_text("この色を削除").clicked() {
                    remove = Some(name.clone());
                }
            }
            if used == 0 {
                ui.label(RichText::new("未使用").color(COLOR_DIM).small());
            }
        });
    }
    if let Some((n, to)) = share {
        app.set_color_shared(&n, to);
    }
    if let Some(n) = remove {
        let users = app.recipe.to_json_pretty().matches(&format!("\"${n}\"")).count();
        app.edit(None, |r| {
            r.colors.remove(&n);
        });
        if users > 0 {
            app.set_status(false, format!("色 ${n} を削除しました。{users} か所で使われています（Ctrl+Z で戻せます）"));
        }
    }
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut app.new_color_name).desired_width(120.0).hint_text("新しい色の名前"));
        let name = app.new_color_name.trim().to_string();
        let valid = !name.is_empty()
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !app.recipe.colors.contains_key(&name);
        if ui.add_enabled(valid, egui::Button::new("追加")).clicked() {
            app.edit(None, |r| {
                r.colors.insert(name, "#2563eb".into());
            });
            app.new_color_name.clear();
        }
    });
}

/// 色の注意（見えにくい固定色など）。実寸プレビューの下に出す。
pub fn color_notes_ui(app: &VectorMonApp, ui: &mut egui::Ui) {
    let notes = vmon_core::color::color_notes(&app.recipe, &app.ev);
    for n in notes {
        ui.label(RichText::new(format!("色: {n}")).color(COLOR_WARN).small());
    }
}
