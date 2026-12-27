//! モディファイア欄（ミラー・回転配列・引き算・交差・広げた形）。

use super::*;

pub(super) fn modifier_label(kind: &str) -> &str {
    match kind {
        "mirror" => "ミラー",
        "rotate_array" => "回転配列",
        "subtract" => "引き算（切り抜き）",
        "intersect" => "交差（型の内側だけ残す）",
        "offset" => "広げた形（オフセット）",
        other => other,
    }
}

pub(super) fn ids_text(ids: &[String]) -> String {
    ids.join(", ")
}

pub(super) fn parse_ids(s: &str) -> Vec<String> {
    s.split([',', ' ', '、'])
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect()
}

/// モディファイア（ミラー・回転配列・引き算・交差）の一覧と編集。
/// その切り抜きが今切っている図形の id（描く図形の並び順。複製は元の図形で数える）。
fn cut_targets(app: &VectorMonApp, mi: usize) -> Vec<String> {
    let Some(ci) = app.ev.cuts.iter().position(|c| c.modifier == mi) else { return Vec::new() };
    let mut idx: Vec<usize> = app.ev.scene.iter().filter(|it| !it.copy && it.cuts.iter().any(|r| r.cut == ci)).map(|it| it.entity).collect();
    idx.sort_unstable();
    idx.dedup();
    idx.into_iter().filter_map(|i| app.recipe.entities.get(i)).map(|e| e.id.clone()).collect()
}

pub(super) fn modifiers_section(app: &mut VectorMonApp, ui: &mut egui::Ui) {
    section(ui, "モディファイア");
    if app.recipe.modifiers.is_empty() {
        ui.label(RichText::new("ありません（ミラー・回転配列・引き算・交差・広げた形を足せます）").color(COLOR_DIM));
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
        let sel_ids: Vec<String> = app.selection().into_iter().filter_map(|i| app.recipe.entities.get(i)).map(|e| e.id.clone()).collect();
        let put_tip = if sel_ids.is_empty() { "キャンバスで図形を選んでから押すと、選んでいる図形を入れます".to_string() } else { format!("選んでいる図形（{}）を入れます", sel_ids.join(", ")) };
        ui.horizontal(|ui| {
            ui.label(if is_bool { "切られる図形" } else { "対象" });
            let all_before = is_bool && m.entities.is_empty();
            if all_before {
                ui.label(RichText::new("型より前の全部").color(COLOR_DIM));
            } else if let Some(s) = text_field(ui, ("mod_ent", mi), &ids_text(&m.entities), 150.0, "id, id") {
                let ids = parse_ids(&s);
                app.edit(None, |r| r.modifiers[mi].entities = ids);
            }
            if ui.add_enabled(!sel_ids.is_empty(), egui::Button::new("選択を入れる").small()).on_hover_text(&put_tip).on_disabled_hover_text(&put_tip).clicked() {
                let ids = sel_ids.clone();
                app.edit(None, |r| r.modifiers[mi].entities = ids);
            }
        });
        if is_bool {
            let mut all_before = m.entities.is_empty();
            if ui
                .checkbox(&mut all_before, "型より前（下）に描く図形をすべて切る")
                .on_hover_text("切られる図形を書かず、型の図形より前に並ぶ図形すべてを切ります（補助線と型の図形は切りません。型より後に足した図形は切られません）")
                .changed()
            {
                // 外すときは、今切られている図形を書き出して始める
                let ids: Vec<String> = if all_before { Vec::new() } else { cut_targets(app, mi) };
                app.edit(None, |r| r.modifiers[mi].entities = ids);
            }
        }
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
                    if ui.add_enabled(!sel_ids.is_empty(), egui::Button::new("選択を入れる").small()).on_hover_text(&put_tip).on_disabled_hover_text(&put_tip).clicked() {
                        let ids = sel_ids.clone();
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
            "offset" => {
                numrow(app, ui, "広げる量", "amount", m.amount.clone(), "1（負なら内へ）", |m, v| m.amount = v);
                ui.horizontal(|ui| {
                    ui.label("角");
                    let round = m.join.as_deref() != Some("miter");
                    for (v, l) in [(true, "丸く"), (false, "とがらせる")] {
                        if ui.selectable_label(round == v, l).clicked() && round != v {
                            app.edit(None, |r| r.modifiers[mi].join = (!v).then(|| "miter".into()));
                        }
                    }
                });
                let mut keep = m.keep.unwrap_or(true);
                if ui.checkbox(&mut keep, "元の図形も描く").on_hover_text("外すと広げた形だけを描きます（元の図形は残っていて、寸法で形を変えられます）").changed() {
                    app.edit(None, |r| r.modifiers[mi].keep = (!keep).then_some(false));
                }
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
        if ui
            .button("追加")
            .on_hover_text("選んでいる図形を対象にして追加します。引き算・交差は、いちばん上に描く図形が型、ほかが切られる図形。1 つだけ選んでいれば、それを型にして、それより前に描く図形すべてを切ります")
            .clicked()
        {
            let kind = app.new_mod_kind.clone();
            app.add_modifier(&kind);
        }
    });
}
