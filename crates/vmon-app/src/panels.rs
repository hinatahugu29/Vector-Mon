//! 左パネル（パラメータ・図形・拘束・診断）と右パネル（インスペクタ・実寸プレビュー・書き出し）。

use eframe::egui::{self, Color32, RichText};
use vmon_core::constraints::ConstraintState;
use vmon_core::edit::freeze_field;
use vmon_core::eval::Level;
use vmon_core::recipe::{
    CONSTRAINT_KINDS, ENTITY_KINDS, Entity, MODIFIER_KINDS, Modifier, Num, Param, fmt_num,
};
use vmon_core::render::{RenderOptions, render_icon};
use vmon_core::samples::SAMPLES;

use crate::app::{BG_DARK, BG_LIGHT, FG_ON_DARK, FG_ON_LIGHT, VectorMonApp};
use crate::widgets::{COLOR_BAD, COLOR_DIM, COLOR_EXPR, COLOR_OK, COLOR_SET, COLOR_WARN, NumEdit, NumField, text_field, value_label};

pub const PREVIEW_SIZES: [u32; 5] = [16, 24, 32, 48, 64];

#[derive(Default)]
pub struct PreviewCache {
    rev: u64,
    textures: Vec<egui::TextureHandle>,
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(title).strong().size(15.0));
    ui.separator();
}

fn kind_label(kind: &str) -> &str {
    match kind {
        "line" => "直線",
        "polyline" => "折れ線",
        "rect" => "矩形",
        "circle" => "円",
        "arc" => "円弧",
        "ellipse" => "楕円",
        "polygon" => "正多角形",
        _ => vmon_core::recipe::SHAPE_PRESETS.iter().find(|(k, _)| *k == kind).map_or(kind, |(_, l)| l),
    }
}

pub fn left_panel(app: &mut VectorMonApp, ui: &mut egui::Ui, _ctx: &egui::Context) {
    section(ui, "サンプル");
    ui.horizontal_wrapped(|ui| {
        for (i, (name, _)) in SAMPLES.iter().enumerate() {
            if ui.button(*name).clicked() {
                app.load_sample(i);
            }
        }
    });

    section(ui, "キャンバス");
    egui::Grid::new("canvas_grid").num_columns(3).show(ui, |ui| {
        let fields: [(&str, Num); 3] = [
            ("幅", app.recipe.canvas.width.clone()),
            ("高さ", app.recipe.canvas.height.clone()),
            ("余白", app.recipe.canvas.padding.clone()),
        ];
        let values = [app.ev.width, app.ev.height, app.ev.padding];
        for (k, ((label, num), v)) in fields.into_iter().zip(values).enumerate() {
            ui.label(label);
            let field = NumField::new(ui, ("canvas", k), &num, 110.0);
            let field = if k < 2 { field.step(Some(1.0)).range(Some(1.0), Some(4096.0)) } else { field.range(Some(0.0), None) };
            if let Some(NumEdit { value: n, gesture }) = field.show(ui) {
                app.edit(gesture.then_some("canvas-num"), |r| match k {
                    0 => r.canvas.width = n,
                    1 => r.canvas.height = n,
                    _ => r.canvas.padding = n,
                });
            }
            value_label(ui, Some(v));
            ui.end_row();
        }
        ui.label("背景");
        let bg = app.recipe.canvas.background.clone().unwrap_or_default();
        if let Some(s) = text_field(ui, "canvas_bg", &bg, 110.0, "なし（透明）") {
            app.edit(None, |r| r.canvas.background = (!s.trim().is_empty()).then(|| s.trim().to_string()));
        }
        ui.end_row();
    });

    section(ui, "パラメータ");
    ui.label(RichText::new("変えると図形がレシピから作り直されます。式では $名前 で参照します。").color(COLOR_DIM).small());
    if app.set.is_some() {
        ui.label(RichText::new("「セット」の印は共通パラメータです。変えるとセットの全アイコンに反映されます。").color(COLOR_SET).small());
    }
    let mut acts = ParamActs::default();
    // 見出しのないものを先に、見出しごとに最初に出てきた順でまとめる
    let mut sections: Vec<(Option<String>, Vec<usize>)> = Vec::new();
    for (i, p) in app.recipe.parameters.0.iter().enumerate() {
        match sections.iter_mut().find(|(g, _)| *g == p.group) {
            Some((_, v)) => v.push(i),
            None => sections.push((p.group.clone(), vec![i])),
        }
    }
    sections.sort_by_key(|(g, _)| g.is_some());
    for (group, idx) in &sections {
        let rows = |ui: &mut egui::Ui, app: &mut VectorMonApp, acts: &mut ParamActs| {
            for (k, &i) in idx.iter().enumerate() {
                let prev = k.checked_sub(1).map(|k| idx[k]);
                let next = idx.get(k + 1).copied();
                param_row(ui, app, i, prev, next, acts);
            }
        };
        match group {
            None => rows(ui, app, &mut acts),
            Some(g) => {
                egui::CollapsingHeader::new(RichText::new(format!("{g}（{}）", idx.len())).strong())
                    .id_salt(("param_group", g))
                    .default_open(true)
                    .show(ui, |ui| rows(ui, app, &mut acts));
            }
        }
    }
    let ParamActs { share, remove, moved, rename, regroup } = acts;
    if let Some((i, g)) = regroup {
        app.edit(None, |r| r.parameters.0[i].group = g);
    }
    if let Some(i) = remove {
        app.edit(None, |r| {
            r.parameters.0.remove(i);
        });
    }
    if let Some((a, b)) = moved {
        app.edit(None, |r| r.parameters.0.swap(a, b));
    }
    if let Some((name, to_shared)) = share {
        app.set_param_shared(&name, to_shared);
    }
    if let Some((old, new)) = rename {
        let mut n = None;
        app.edit(None, |r| n = r.rename_param(&old, &new));
        match n {
            Some(n) => app.set_status(true, format!("${old} を ${new} に変え、参照 {n} か所を書き換えました")),
            None => app.set_status(false, format!("「{new}」にはできません（英数字と _ だけ、ほかのパラメータと重ならない名前）")),
        }
    }
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut app.new_param_name).desired_width(120.0).hint_text("新しい名前"));
        let name = app.new_param_name.trim().to_string();
        let valid = !name.is_empty()
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && app.recipe.parameters.get(&name).is_none();
        if ui.add_enabled(valid, egui::Button::new("追加")).clicked() {
            app.edit(None, |r| {
                r.parameters.0.push(Param { name, value: Num::Lit(1.0), min: Some(0.0), max: Some(12.0), step: Some(0.5), group: None })
            });
            app.new_param_name.clear();
        }
    });

    section(ui, "色とスタイル");
    crate::style_ui::palette_section(app, ui);
    egui::CollapsingHeader::new("既定のスタイル（全図形）").default_open(false).show(ui, |ui| {
        crate::style_ui::style_grid(app, ui, crate::style_ui::StyleTarget::Default);
    });

    section(ui, "図形");
    let mut action: Option<(&str, usize)> = None;
    for (i, e) in app.recipe.entities.iter().enumerate() {
        let err = matches!(app.ev.entities.get(i), Some(Err(_)));
        let mut text = RichText::new(format!(
            "{}  {}{}{}",
            e.id,
            kind_label(&e.kind),
            if e.construction { "（補助線）" } else { "" },
            if e.hidden { "（非表示）" } else { "" }
        ));
        if err {
            text = text.color(COLOR_BAD);
        }
        ui.horizontal(|ui| {
            if ui.selectable_label(app.selected == Some(i), text).clicked() {
                app.selected = Some(i);
                app.selected2 = None;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").on_hover_text("削除").clicked() {
                    action = Some(("del", i));
                }
                if ui.small_button("↓").clicked() {
                    action = Some(("down", i));
                }
                if ui.small_button("↑").clicked() {
                    action = Some(("up", i));
                }
            });
        });
    }
    match action {
        Some(("del", i)) => app.delete_entity(i),
        Some(("up", i)) if i > 0 => {
            app.edit(None, |r| r.entities.swap(i, i - 1));
            app.selected = Some(i - 1);
        }
        Some(("down", i)) if i + 1 < app.recipe.entities.len() => {
            app.edit(None, |r| r.entities.swap(i, i + 1));
            app.selected = Some(i + 1);
        }
        _ => {}
    }
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("new_kind")
            .selected_text(kind_label(&app.new_kind).to_string())
            .show_ui(ui, |ui| {
                for k in ENTITY_KINDS {
                    ui.selectable_value(&mut app.new_kind, k.to_string(), kind_label(k));
                }
                ui.separator();
                for (k, label) in vmon_core::recipe::SHAPE_PRESETS {
                    ui.selectable_value(&mut app.new_kind, k.to_string(), *label);
                }
            });
        if ui.button("図形を追加").clicked() {
            let kind = app.new_kind.clone();
            let id = app.recipe.fresh_id(&kind);
            let e = Entity::new_preset(&kind, id.clone()).unwrap_or_else(|| Entity::new_default(&kind, id));
            app.edit(None, |r| r.entities.push(e));
            app.selected = Some(app.recipe.entities.len() - 1);
        }
    });

    modifiers_section(app, ui);

    section(ui, "拘束");
    if app.recipe.constraints.is_empty() {
        ui.label(RichText::new("拘束はありません").color(COLOR_DIM));
    }
    let mut remove_c = None;
    let mut toggle_c = None;
    let mut bake_c = None;
    let mut hl = Vec::new();
    for st in &app.ev.constraints {
        let c = &app.recipe.constraints[st.index];
        let (mark, col, detail) = match &st.state {
            ConstraintState::Satisfied => ("✔", COLOR_OK, String::new()),
            ConstraintState::Violated => ("✖", COLOR_BAD, format!("満たしていない（残差 {}）", fmt_num(st.residual))),
            ConstraintState::Unevaluated(r) => ("？", COLOR_WARN, format!("未評価: {r}")),
        };
        let mut desc = format!("{} {}", c.kind, c.a.as_deref().unwrap_or(""));
        if let Some(b) = &c.b {
            desc.push_str(&format!(" · {b}"));
        }
        if let Some(v) = &c.value {
            desc.push_str(&format!(" = {}", v.to_text()));
        }
        let row = ui.horizontal(|ui| {
            ui.colored_label(col, mark);
            let resp = ui.label(RichText::new(desc).monospace().small());
            let mut hover = c.note.clone().unwrap_or_default();
            if !detail.is_empty() {
                hover = format!("{hover}\n{detail}");
            }
            if !hover.trim().is_empty() {
                resp.on_hover_text(hover.trim());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").clicked() {
                    remove_c = Some(st.index);
                }
                let mut en = c.enabled;
                if ui.checkbox(&mut en, "").on_hover_text("有効／無効").changed() {
                    toggle_c = Some(st.index);
                }
                if vmon_core::bake::BAKEABLE.contains(&c.kind.as_str())
                    && ui
                        .small_button("式に")
                        .on_hover_text("この関係を、片方の図形の数値を式（@id.点.x など）に書き換えて構造にします。拘束は確認用に残ります")
                        .clicked()
                {
                    bake_c = Some(st.index);
                }
            });
        });
        if row.response.contains_pointer() {
            for r in [c.a.as_deref(), c.b.as_deref()].into_iter().flatten() {
                let (id, pt) = r.split_once('.').map_or((r, None), |(i, p)| (i, Some(p.to_string())));
                if let Some(i) = app.recipe.entity_index(id) {
                    hl.push((i, pt));
                }
            }
        }
        if let Some(note) = &c.note {
            ui.label(RichText::new(format!("    {note}")).color(COLOR_DIM).small());
        }
        if !detail.is_empty() {
            ui.label(RichText::new(format!("    {detail}")).color(col).small());
        }
    }
    app.highlight.extend(hl);
    if let Some(i) = bake_c {
        let mut res = Err(String::new());
        app.edit(None, |r| res = vmon_core::bake::bake_constraint(r, i));
        match res {
            Ok(m) => app.set_status(true, m),
            Err(m) => app.set_status(false, format!("式にできませんでした: {m}")),
        }
    }
    if let Some(i) = remove_c {
        app.edit(None, |r| {
            r.constraints.remove(i);
        });
    }
    if let Some(i) = toggle_c {
        app.edit(None, |r| r.constraints[i].enabled = !r.constraints[i].enabled);
    }
    if ui.button("拘束を解く").on_hover_text("数値で書かれた寸法だけを動かして拘束を満たします（式とパラメータは動かしません）").clicked() {
        app.solve_now(&[]);
    }
    egui::CollapsingHeader::new("拘束を追加").show(ui, |ui| {
        let nc = &mut app.new_constraint;
        egui::Grid::new("new_c").num_columns(2).show(ui, |ui| {
            ui.label("種類");
            egui::ComboBox::from_id_salt("nc_kind")
                .selected_text(nc.kind.clone())
                .show_ui(ui, |ui| {
                    for k in CONSTRAINT_KINDS {
                        ui.selectable_value(&mut nc.kind, k.to_string(), *k);
                    }
                });
            ui.end_row();
            for (label, slot) in [("a", &mut nc.a), ("b", &mut nc.b)] {
                ui.label(label);
                let mut s = slot.clone().unwrap_or_default();
                if ui.add(egui::TextEdit::singleline(&mut s).desired_width(140.0).hint_text("例: handle.p1")).changed() {
                    *slot = (!s.trim().is_empty()).then(|| s.trim().to_string());
                }
                ui.end_row();
            }
            ui.label("value");
            let mut s = nc.value.as_ref().map(Num::to_text).unwrap_or_default();
            if ui.add(egui::TextEdit::singleline(&mut s).desired_width(140.0).hint_text("distance / angle")).changed() {
                nc.value = (!s.trim().is_empty()).then(|| Num::from_text(&s));
            }
            ui.end_row();
        });
        if ui.button("追加").clicked() {
            let c = app.new_constraint.clone();
            app.edit(None, |r| r.constraints.push(c));
        }
    });

    section(ui, "診断");
    if app.ev.diagnostics.is_empty() {
        ui.colored_label(COLOR_OK, "エラーはありません");
    }
    for d in &app.ev.diagnostics {
        let col = if d.level == Level::Error { COLOR_BAD } else { COLOR_WARN };
        ui.colored_label(col, format!("{}: {}", d.place, d.message));
    }
}

pub fn right_panel(app: &mut VectorMonApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    section(ui, "インスペクタ");
    match app.selected {
        None => {
            ui.label(RichText::new("図形一覧かキャンバスで図形を選びます。").color(COLOR_DIM));
        }
        Some(i) => inspector(app, ui, i),
    }

    section(ui, "実寸プレビュー");
    preview(app, ui, ctx);
    pixel_check(app, ui);
    crate::style_ui::color_notes_ui(app, ui);

    section(ui, "書き出し");
    ui.horizontal(|ui| {
        if ui.button("SVG を書き出す...").clicked() {
            app.export_svg();
        }
        if ui.button("SVG をコピー").clicked() {
            app.copy_svg(ctx);
        }
    });
    ui.horizontal(|ui| {
        if ui.button("輪郭 SVG を書き出す...").on_hover_text("線を輪郭にし、切り抜きと合わせて 1 本のパスにした SVG（塗りだけ・1 色）").clicked() {
            app.export_outline_svg();
        }
        if ui.button("輪郭 SVG をコピー").clicked() {
            app.copy_outline_svg(ctx);
        }
    });
    {
        let o = app.outline();
        let mut info = format!("輪郭: 形 {}・輪郭 {}・点 {}", o.shapes.len(), o.contour_count(), o.point_count());
        for n in &o.notes {
            info.push_str(&format!("\n注意: {n}"));
        }
        ui.label(RichText::new(info).color(COLOR_DIM).small());
    }
    ui.horizontal(|ui| {
        if ui.button("PNG を書き出す...").clicked() {
            app.export_png();
        }
        egui::ComboBox::from_id_salt("png_size")
            .selected_text(format!("{} px", app.settings.png_size))
            .show_ui(ui, |ui| {
                for s in [16, 24, 32, 48, 64, 128, 256, 512, 1024] {
                    ui.selectable_value(&mut app.settings.png_size, s, format!("{s} px"));
                }
            });
    });
    ui.label(
        RichText::new("currentColor は SVG ではそのまま、PNG では編集中の背景に合う色（明: 濃紺 / 暗: 白）で塗ります。")
            .color(COLOR_DIM)
            .small(),
    );
    ui.horizontal(|ui| {
        if ui.button("JSON をコピー").clicked() {
            app.copy_json(ctx);
        }
        if ui.button("JSON を貼り付け").clicked() {
            app.paste_recipe();
        }
        if ui.button("AI 説明書をコピー").clicked() {
            app.copy_guide(ctx);
        }
    });
}

fn inspector(app: &mut VectorMonApp, ui: &mut egui::Ui, i: usize) {
    let Some(e) = app.recipe.entities.get(i).cloned() else { return };
    let ee = app.ev.entities.get(i).cloned();
    ui.horizontal(|ui| {
        ui.label("id");
        if let Some(s) = text_field(ui, ("ent_id", i), &e.id, 140.0, "")
            && !s.trim().is_empty()
        {
            let s = s.trim().to_string();
            let valid = s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            let old = e.id.clone();
            if !valid {
                app.set_status(false, "id は英数字と _ だけにしてください");
            } else if app.recipe.entity_index(&s).is_some() {
                app.set_status(false, format!("id「{s}」はすでに使われています"));
            } else {
                let mut n = 0;
                app.edit(None, |r| n = r.rename_entity(&old, &s).unwrap_or(0));
                app.set_status(true, format!("id を「{old}」から「{s}」に変え、参照 {n} か所を書き換えました"));
            }
        }
        ui.label(RichText::new(kind_label(&e.kind)).color(COLOR_DIM));
    });
    if let Some(Err(m)) = &ee {
        ui.colored_label(COLOR_BAD, m);
    }
    ui.label(RichText::new("数値か式（例: $padding、12 - $padding、@lens.cx）。橙は式で、ドラッグでは動きません。").color(COLOR_DIM).small());
    let mut freeze: Option<String> = None;
    let mut promote: Option<(String, f64)> = None;
    let mut drop_opt: Option<String> = None;
    let optional = Entity::optional_schema(&e.kind);
    egui::Grid::new(("fields", i)).num_columns(4).striped(true).show(ui, |ui| {
        for key in e.field_keys() {
            let cur = e.field(&key).cloned().unwrap_or(Num::Expr(String::new()));
            ui.label(RichText::new(&key).monospace());
            let (step, lo, hi) = field_step(&key, app.settings.snap);
            let v = ee.as_ref().and_then(|r| r.as_ref().ok()).and_then(|x| x.value(&key));
            if let Some(NumEdit { value: n, gesture }) = NumField::new(ui, ("field", i, &key), &cur, 150.0).step(Some(step)).range(lo, hi).show(ui) {
                let key2 = key.clone();
                let group = format!("field-num-{i}-{key}");
                // 未定義の $名前 を打ったら、今の値でパラメータを作る
                let now = v.unwrap_or(0.0);
                let mut created = None;
                app.edit(gesture.then_some(group.as_str()), |r| {
                    created = vmon_core::edit::create_missing_param(r, &n, now, step);
                    r.entities[i].set_field(&key2, n);
                });
                if let Some(name) = created {
                    app.set_status(true, format!("パラメータ ${name} を今の値 {} で作りました", fmt_num(now)));
                }
            }
            value_label(ui, v);
            ui.horizontal(|ui| {
                if e.field(&key).is_none() {
                    // 書かれていない（既定値）項目にはボタンを出さない
                } else if cur.is_expr() {
                    if ui.small_button("数値に固定").on_hover_text("式を今の値に置き換えます（ドラッグで動かせるようになります）").clicked() {
                        freeze = Some(key.clone());
                    }
                } else if ui.small_button("変数に").on_hover_text("今の値でパラメータを作り、この項目をそのパラメータで書きます（ほかの図形からも $名前 で使えます）").clicked() {
                    promote = Some((key.clone(), step));
                }
                if optional.iter().any(|(k, _, _)| *k == key) && ui.small_button("×").on_hover_text("この追加の寸法を外す").clicked() {
                    drop_opt = Some(key.clone());
                }
            });
            ui.end_row();
        }
    });
    if let Some(k) = freeze {
        let ev = app.ev.clone();
        app.edit(None, |r| {
            freeze_field(r, &ev, i, &k);
        });
    }
    if let Some((k, step)) = promote {
        let mut name = None;
        app.edit(None, |r| name = vmon_core::edit::promote_to_param(r, i, &k, step));
        if let Some(name) = name {
            app.set_status(true, format!("パラメータ ${name} を作り、{k} を ${name} にしました（名前はパラメータ欄で変えられます）"));
        }
    }
    if let Some(k) = drop_opt {
        app.edit(None, |r| r.entities[i].clear_optional(&k));
    }
    let missing: Vec<_> = optional.iter().filter(|(k, _, _)| e.field(k).is_none()).collect();
    let has_close = e.kind == "arc" || (e.kind == "ellipse" && (e.start.is_some() || e.end.is_some()));
    if !missing.is_empty() || has_close {
        ui.horizontal_wrapped(|ui| {
            if has_close {
                ui.label("閉じ方");
                let cur = e.close.clone().unwrap_or_else(|| "open".into());
                let label = |k: &str| match k {
                    "chord" => "弓形（180° で半円）",
                    "pie" => "扇形",
                    _ => "開いた線",
                };
                egui::ComboBox::from_id_salt(("arc_close", i)).selected_text(label(&cur)).show_ui(ui, |ui| {
                    for k in vmon_core::recipe::ARC_CLOSE_KINDS {
                        if ui.selectable_label(cur == *k, label(k)).clicked() {
                            let v = (*k != "open").then(|| k.to_string());
                            app.edit(None, |r| r.entities[i].close = v);
                        }
                    }
                });
            }
            for (k, def, desc) in missing {
                if ui.small_button(format!("＋{desc}")).clicked() {
                    app.edit(None, |r| {
                        r.entities[i].set_field(k, Num::lit(*def));
                    });
                }
            }
        });
    }
    if e.kind == "polyline" {
        ui.horizontal(|ui| {
            let mut closed = e.closed;
            if ui.checkbox(&mut closed, "閉じる").changed() {
                app.edit(None, |r| r.entities[i].closed = closed);
            }
            if ui.small_button("点を追加").clicked() {
                app.edit(None, |r| {
                    if let Some(pts) = r.entities[i].points.as_mut() {
                        let last = pts.last().cloned().unwrap_or([Num::Lit(12.0), Num::Lit(12.0)]);
                        pts.push(last);
                    }
                });
            }
            if ui.small_button("最後の点を削除").clicked() {
                app.edit(None, |r| {
                    if let Some(pts) = r.entities[i].points.as_mut()
                        && pts.len() > 2
                    {
                        pts.pop();
                        let n = pts.len();
                        if let Some(rs) = r.entities[i].rounds.as_mut() {
                            rs.truncate(n);
                        }
                    }
                });
            }
            if e.rounds.is_none() {
                if ui.small_button("角ごとの角丸").on_hover_text("角ごとに半径を変えられるようにします（rounds.0, rounds.1, … が角の番号。両端は角ではありません）").clicked() {
                    let n = e.points.as_ref().map_or(0, Vec::len);
                    let r0 = e.round.clone().unwrap_or(Num::Lit(1.0));
                    app.edit(None, |r| r.entities[i].rounds = Some(vec![r0; n]));
                }
            } else if ui.small_button("角ごとをやめる").on_hover_text("rounds を外し、round（全部の角が同じ）に戻します").clicked() {
                app.edit(None, |r| r.entities[i].rounds = None);
            }
        });
    }
    ui.horizontal(|ui| {
        let mut c = e.construction;
        if ui.checkbox(&mut c, "作図補助線").changed() {
            app.edit(None, |r| r.entities[i].construction = c);
        }
        let mut h = e.hidden;
        if ui.checkbox(&mut h, "非表示").changed() {
            app.edit(None, |r| r.entities[i].hidden = h);
        }
    });
    relate_section(app, ui, i);
    ui.label(RichText::new("スタイル（既定 = レシピ全体の既定に従う）").small());
    crate::style_ui::style_grid(app, ui, crate::style_ui::StyleTarget::Entity(i));
}

fn preview(app: &mut VectorMonApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    if app.preview.rev != app.rev || app.preview.textures.is_empty() {
        app.preview.textures.clear();
        for (bg, fg) in [(BG_LIGHT, FG_ON_LIGHT), (BG_DARK, FG_ON_DARK)] {
            for s in PREVIEW_SIZES {
                let opts = RenderOptions {
                    foreground: fg,
                    background: Some(app.ev.background.unwrap_or(bg)),
                };
                let img = match render_icon(&app.ev, s, &opts) {
                    Some(pm) => egui::ColorImage::from_rgba_premultiplied(
                        [pm.width() as usize, pm.height() as usize],
                        pm.data(),
                    ),
                    None => egui::ColorImage::new([s as usize, s as usize], vec![Color32::RED; (s * s) as usize]),
                };
                app.preview.textures.push(ctx.load_texture(format!("pv{s}"), img, egui::TextureOptions::NEAREST));
            }
        }
        app.preview.rev = app.rev;
    }
    let ppp = ctx.pixels_per_point();
    ui.label(RichText::new("1 画素 = 画面の 1 ピクセルで表示しています").color(COLOR_DIM).small());
    for (row, bg) in [(0usize, BG_LIGHT), (1, BG_DARK)] {
        let frame = egui::Frame::NONE
            .fill(Color32::from_rgb(bg[0], bg[1], bg[2]))
            .inner_margin(8.0)
            .corner_radius(4.0);
        frame.show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (k, s) in PREVIEW_SIZES.iter().enumerate() {
                    let tex = &app.preview.textures[row * PREVIEW_SIZES.len() + k];
                    let size = tex.resolution_vec2() / ppp;
                    ui.add(egui::Image::new((tex.id(), size))).on_hover_text(format!("{s} px"));
                }
            });
        });
    }
    ui.horizontal(|ui| {
        for s in PREVIEW_SIZES {
            ui.label(RichText::new(format!("{s}")).color(COLOR_DIM).small());
        }
        ui.label(RichText::new("px").color(COLOR_DIM).small());
    });
}

fn modifier_label(kind: &str) -> &str {
    match kind {
        "mirror" => "ミラー",
        "rotate_array" => "回転配列",
        "subtract" => "引き算（切り抜き）",
        "intersect" => "交差（型の内側だけ残す）",
        other => other,
    }
}

fn ids_text(ids: &[String]) -> String {
    ids.join(", ")
}

fn parse_ids(s: &str) -> Vec<String> {
    s.split([',', ' ', '、'])
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect()
}

/// モディファイア（ミラー・回転配列・引き算・交差）の一覧と編集。
fn modifiers_section(app: &mut VectorMonApp, ui: &mut egui::Ui) {
    section(ui, "モディファイア");
    if app.recipe.modifiers.is_empty() {
        ui.label(RichText::new("ありません（ミラー・回転配列・引き算・交差を足せます）").color(COLOR_DIM));
    }
    let diag_for = |app: &VectorMonApp, mi: usize| -> Vec<String> {
        let place = format!("modifiers[{mi}]");
        app.ev
            .diagnostics
            .iter()
            .filter(|d| d.place == place || d.place.starts_with(&format!("{place}.")))
            .map(|d| d.message.clone())
            .collect()
    };
    let mut remove = None;
    for mi in 0..app.recipe.modifiers.len() {
        let m = app.recipe.modifiers[mi].clone();
        let diags = diag_for(app, mi);
        ui.horizontal(|ui| {
            let mark = if diags.is_empty() { RichText::new("●").color(COLOR_OK) } else { RichText::new("●").color(COLOR_BAD) };
            ui.label(mark.small());
            ui.label(RichText::new(modifier_label(&m.kind)).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").on_hover_text("削除").clicked() {
                    remove = Some(mi);
                }
            });
        });
        let is_bool = m.kind == "subtract" || m.kind == "intersect";
        ui.horizontal(|ui| {
            ui.label(if is_bool { "切られる図形" } else { "対象" });
            if let Some(s) = text_field(ui, ("mod_ent", mi), &ids_text(&m.entities), 150.0, "id, id") {
                let ids = parse_ids(&s);
                app.edit(None, |r| r.modifiers[mi].entities = ids);
            }
        });
        let numrow = |app: &mut VectorMonApp, ui: &mut egui::Ui, label: &str, key: &str, cur: Option<Num>, def: &str, set: fn(&mut Modifier, Option<Num>)| {
            ui.horizontal(|ui| {
                ui.label(label);
                let shown = cur.clone().unwrap_or(Num::Expr(String::new()));
                let step = if key == "count" { 1.0 } else if key == "step" { 5.0 } else { 0.5 };
                let field = NumField::new(ui, ("mod_num", mi, key.to_string()), &shown, 110.0).step(Some(step)).allow_empty();
                if let Some(NumEdit { value: n, gesture }) = field.show(ui) {
                    let v = match &n {
                        Num::Expr(s) if s.trim().is_empty() => None,
                        _ => Some(n),
                    };
                    let group = format!("mod-num-{mi}-{key}");
                    app.edit(gesture.then_some(group.as_str()), |r| set(&mut r.modifiers[mi], v));
                }
                if cur.is_none() {
                    ui.label(RichText::new(format!("省略時 {def}")).color(COLOR_DIM).small());
                }
            });
        };
        match m.kind.as_str() {
            "subtract" | "intersect" => {
                ui.horizontal(|ui| {
                    ui.label("型の図形");
                    if let Some(s) = text_field(ui, ("mod_cut", mi), &ids_text(&m.cutters), 150.0, "id, id") {
                        let ids = parse_ids(&s);
                        app.edit(None, |r| r.modifiers[mi].cutters = ids);
                    }
                });
                numrow(app, ui, "すき間", "gap", m.gap.clone(), "0", |m, v| m.gap = v);
                let mut keep = m.keep.unwrap_or(false);
                if ui.checkbox(&mut keep, "型の図形も描く").changed() {
                    app.edit(None, |r| r.modifiers[mi].keep = keep.then_some(true));
                }
            }
            "mirror" => {
                ui.horizontal(|ui| {
                    ui.label("軸");
                    let axis = m.axis.clone().unwrap_or_else(|| "vertical".into());
                    for (v, l) in [("vertical", "左右"), ("horizontal", "上下")] {
                        if ui.selectable_label(axis == v, l).clicked() && axis != v {
                            app.edit(None, |r| r.modifiers[mi].axis = Some(v.into()));
                        }
                    }
                });
                numrow(app, ui, "位置", "at", m.at.clone(), "中心", |m, v| m.at = v);
            }
            "rotate_array" => {
                numrow(app, ui, "個数", "count", m.count.clone(), "1", |m, v| m.count = v);
                numrow(app, ui, "中心 x", "cx", m.cx.clone(), "中心", |m, v| m.cx = v);
                numrow(app, ui, "中心 y", "cy", m.cy.clone(), "中心", |m, v| m.cy = v);
                numrow(app, ui, "角度", "step", m.step.clone(), "360/個数", |m, v| m.step = v);
            }
            _ => {}
        }
        for d in diags {
            ui.colored_label(COLOR_BAD, RichText::new(d).small());
        }
        ui.add_space(4.0);
    }
    if let Some(mi) = remove {
        app.edit(None, |r| {
            r.modifiers.remove(mi);
        });
    }
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("new_mod_kind")
            .selected_text(modifier_label(&app.new_mod_kind))
            .show_ui(ui, |ui| {
                for k in MODIFIER_KINDS {
                    ui.selectable_value(&mut app.new_mod_kind, k.to_string(), modifier_label(k));
                }
            });
        if ui.button("追加").on_hover_text("選択中の図形を対象にして追加します").clicked() {
            let kind = app.new_mod_kind.clone();
            let target: Vec<String> = app.selected.and_then(|i| app.recipe.entities.get(i)).map(|e| vec![e.id.clone()]).unwrap_or_default();
            app.edit(None, |r| {
                r.modifiers.push(Modifier {
                    kind: kind.clone(),
                    entities: target,
                    count: (kind == "rotate_array").then_some(Num::Lit(6.0)),
                    ..Default::default()
                })
            });
            if kind == "subtract" || kind == "intersect" {
                app.set_status(true, "「型の図形」に、切り抜きに使う図形の id を入れてください");
            }
        }
    });
}

/// 画素の揃い: 水平・垂直の辺が、指定の大きさで画素の境目に乗っているか（にじまないか）。
fn pixel_check(app: &mut VectorMonApp, ui: &mut egui::Ui) {
    let natural = app.ev.width.max(app.ev.height).round().max(1.0) as u32;
    let size = if app.pixel_size == 0 { natural } else { app.pixel_size };
    let rep = vmon_core::pixel::check_pixels(&app.recipe, &app.ev, size);
    ui.horizontal(|ui| {
        ui.label(RichText::new("画素の揃い").strong());
        egui::ComboBox::from_id_salt("pixel_size")
            .selected_text(if app.pixel_size == 0 { format!("{natural} px（キャンバスと同じ）") } else { format!("{size} px") })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut app.pixel_size, 0, format!("{natural} px（キャンバスと同じ）"));
                for s in [16, 20, 24, 32, 48] {
                    ui.selectable_value(&mut app.pixel_size, s, format!("{s} px"));
                }
            });
        if rep.issues.is_empty() && rep.notes.is_empty() {
            ui.colored_label(COLOR_OK, "✔ にじむ辺なし");
        } else {
            ui.colored_label(COLOR_WARN, format!("にじむ図形 {}", rep.issues.len()));
        }
    })
    .response
    .on_hover_text("水平・垂直の辺（線なら中心 ± 線幅/2、塗りなら縁）が、その大きさで整数の画素位置に来るかを調べます。斜めの線・曲線は対象外です");
    for n in &rep.notes {
        ui.label(RichText::new(n).color(COLOR_WARN).small());
    }
    for issue in &rep.issues {
        let r = ui.add(
            egui::Label::new(RichText::new(format!("{}: {}", issue.id, issue.message)).color(COLOR_WARN).small())
                .sense(egui::Sense::click()),
        );
        if r.hovered() {
            app.highlight.push((issue.entity, None));
        }
        if r.on_hover_text("クリックで選択").clicked() {
            app.selected = Some(issue.entity);
        }
    }
}

/// 図形の項目ごとの刻みと範囲（数値欄のドラッグ・ホイール用）。
fn field_step(key: &str, snap: f64) -> (f64, Option<f64>, Option<f64>) {
    match key {
        "sides" => (1.0, Some(3.0), Some(64.0)),
        "trim_start" | "trim_end" => (0.05, Some(0.0), Some(1.0)),
        "start" | "end" | "rotation" => (if snap > 0.0 { 15.0 } else { 1.0 }, None, None),
        "r" | "rx" | "ry" | "inner" | "round" => (if snap > 0.0 { snap } else { 0.1 }, Some(0.0), None),
        _ => (if snap > 0.0 { snap } else { 0.1 }, None, None),
    }
}

/// 関係を付ける: 選んだ図形（と Ctrl+クリックした 2 つ目）に付けられる拘束を挙げ、押すと付けて解く。
fn relate_section(app: &mut VectorMonApp, ui: &mut egui::Ui, i: usize) {
    let other = app.selected2.filter(|j| *j != i && *j < app.recipe.entities.len());
    let list = match other {
        Some(j) => vmon_core::relate::suggest_pair(&app.recipe, &app.ev, i, j),
        None => vmon_core::relate::suggest_single(&app.recipe, &app.ev, i),
    };
    ui.add_space(4.0);
    match other {
        Some(j) => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("関係を付ける: {} と {}", app.recipe.entities[i].id, app.recipe.entities[j].id)).strong());
                if ui.small_button("×").on_hover_text("2 つ目の選択を外す").clicked() {
                    app.selected2 = None;
                }
            });
            ui.label(RichText::new(format!("{} を基準にして、{} の数値の寸法を動かします", app.recipe.entities[i].id, app.recipe.entities[j].id)).color(COLOR_DIM).small());
        }
        None => {
            ui.label(RichText::new("関係を付ける").strong());
            ui.label(RichText::new("Ctrl+クリックでもう 1 つ図形を選ぶと、平行・接する・点を重ねる などを付けられます").color(COLOR_DIM).small());
        }
    }
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        for s in &list {
            if ui.small_button(&s.label).on_hover_text(constraint_text(&s.constraint)).clicked() {
                chosen = Some(s.constraint.clone());
            }
        }
    });
    if let Some(c) = chosen {
        let text = constraint_text(&c);
        app.edit(None, |r| r.constraints.push(c));
        // 基準の図形は動かさない
        let pinned: Vec<(usize, String)> = app.recipe.entities[i].field_keys().into_iter().map(|k| (i, k)).collect();
        let last = app.recipe.constraints.len() - 1;
        let violated = app.ev.constraints.iter().any(|c| c.index == last && c.state != ConstraintState::Satisfied);
        if violated {
            app.solve_now(&pinned);
        } else {
            app.set_status(true, format!("拘束 {text} を付けました（すでに満たしています）"));
        }
    }
}

fn constraint_text(c: &vmon_core::recipe::Constraint) -> String {
    let mut s = format!("{} {}", c.kind, c.a.as_deref().unwrap_or(""));
    if let Some(b) = &c.b {
        s.push_str(&format!(" · {b}"));
    }
    s
}

/// パラメータ欄の行で押されたもの（描き終えてからまとめて当てる）。
#[derive(Default)]
struct ParamActs {
    share: Option<(String, bool)>,
    remove: Option<usize>,
    moved: Option<(usize, usize)>,
    rename: Option<(String, String)>,
    /// (パラメータの番号, 新しい見出し)
    regroup: Option<(usize, Option<String>)>,
}

/// パラメータ 1 行（名前・値・並べ替え・削除と、スライダー）。`prev` `next` は同じ見出しの中の前後。
fn param_row(ui: &mut egui::Ui, app: &mut VectorMonApp, i: usize, prev: Option<usize>, next: Option<usize>, acts: &mut ParamActs) {
    let prm = app.recipe.parameters.0[i].clone();
    let shared = app.set.as_ref().map(|s| s.set.has_param(&prm.name));
    let evaluated = app.ev.params.get(i).and_then(|(_, v)| v.as_ref().ok().copied());
    let groups: Vec<String> = {
        let mut g: Vec<String> = app.recipe.parameters.0.iter().filter_map(|p| p.group.clone()).collect();
        g.dedup();
        g.sort();
        g.dedup();
        g
    };
    ui.horizontal(|ui| {
        let menu = egui::containers::menu::MenuButton::new(RichText::new("$").monospace().strong())
            .config(egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside));
        menu.ui(ui, |ui| {
            ui.label(RichText::new("見出し（同じ見出しのパラメータをまとめて折りたためます）").small());
            // メニューの中は Ui の id が毎フレーム同じとは限らないので、欄の id は全体で一意のものにする
            let gid = egui::Id::NULL.with(("param_group_edit", i));
            let cur = prm.group.clone().unwrap_or_default();
            let mut text = ui.data_mut(|d| d.get_temp::<String>(gid)).unwrap_or_else(|| cur.clone());
            let resp = ui.add(egui::TextEdit::singleline(&mut text).id(gid.with("edit")).hint_text("新しい見出し").desired_width(140.0));
            if resp.has_focus() {
                ui.data_mut(|d| d.insert_temp(gid, text));
            } else {
                ui.data_mut(|d| d.remove_temp::<String>(gid));
                if resp.lost_focus() && text.trim() != cur {
                    let s = text.trim().to_string();
                    acts.regroup = Some((i, (!s.is_empty()).then_some(s)));
                    ui.close();
                }
            }
            for g in &groups {
                if prm.group.as_deref() != Some(g.as_str()) && ui.button(format!("「{g}」へ")).clicked() {
                    acts.regroup = Some((i, Some(g.clone())));
                    ui.close();
                }
            }
            if prm.group.is_some() && ui.button("見出しから外す").clicked() {
                acts.regroup = Some((i, None));
                ui.close();
            }
        })
        .0
        .on_hover_text("見出しを付ける・外す");
        if shared == Some(true) {
            ui.label(RichText::new(&prm.name).monospace().strong());
            ui.label(RichText::new("セット").color(COLOR_SET).small())
                .on_hover_text("セット共通のパラメータ。変えるとセットの全アイコンに反映されます");
        } else if let Some(s) = text_field(ui, ("param_name", i), &prm.name, 110.0, "")
            && s.trim() != prm.name
        {
            acts.rename = Some((prm.name.clone(), s.trim().to_string()));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let field = NumField::new(ui, ("param", i), &prm.value, 70.0).step(prm.step).range(prm.min, prm.max);
            if let Some(NumEdit { value: n, gesture }) = field.show(ui) {
                let key = format!("param-num-{i}");
                app.edit(gesture.then_some(key.as_str()), |r| r.parameters.0[i].value = n);
            }
        });
    });
    // 2 行目: スライダー（式なら評価値）と、並べ替え・削除・共通の切り替え
    ui.horizontal(|ui| {
        match prm.value {
            Num::Lit(mut v) => {
                let lo = prm.min.unwrap_or(0.0_f64.min(v));
                let hi = prm.max.unwrap_or((v * 2.0).max(lo + 1.0).max(24.0));
                let step = prm.step.unwrap_or(0.0);
                let resp = ui.add(egui::Slider::new(&mut v, lo..=hi).step_by(step).show_value(false));
                if resp.changed() {
                    let key = format!("param-slider-{i}");
                    app.edit(Some(&key), |r| r.parameters.0[i].value = Num::lit(v));
                }
            }
            Num::Expr(_) => {
                ui.label(RichText::new("式").color(COLOR_EXPR).small());
                value_label(ui, evaluated);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            match shared {
                Some(true) => {
                    if ui.small_button("個別に").on_hover_text("セット共通から外し、このアイコンだけの値にする（ほかのアイコンは自分のレシピの値に戻る）").clicked() {
                        acts.share = Some((prm.name.clone(), false));
                    }
                }
                Some(false) => {
                    if ui.small_button("共通に").on_hover_text("この値をセット共通にする（同じ名前のパラメータを持つアイコンはこの値になる）").clicked() {
                        acts.share = Some((prm.name.clone(), true));
                    }
                    if ui.small_button("×").on_hover_text("このパラメータを削除").clicked() {
                        acts.remove = Some(i);
                    }
                }
                None => {
                    if ui.small_button("×").on_hover_text("このパラメータを削除").clicked() {
                        acts.remove = Some(i);
                    }
                }
            }
            if ui.add_enabled(next.is_some(), egui::Button::new("↓").small()).on_hover_text("下へ（並びは表示とレシピの順だけで、計算には影響しません）").clicked() {
                acts.moved = next.map(|j| (i, j));
            }
            if ui.add_enabled(prev.is_some(), egui::Button::new("↑").small()).on_hover_text("上へ").clicked() {
                acts.moved = prev.map(|j| (i, j));
            }
        });
    });
}
