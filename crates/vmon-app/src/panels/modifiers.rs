//! モディファイア欄（ミラー・回転配列・線形配列・引き算・交差・広げた形）。

use super::*;

pub(super) fn modifier_label(kind: &str) -> &str {
    match kind {
        "mirror" => "ミラー",
        "rotate_array" => "回転配列",
        "linear_array" => "線形配列（ずらして並べる）",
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
/// 欄の id の一覧で `id` を付ける・外す。結果は図形の並び順で、図形の一覧にない id（打ち間違いなど）は後ろに残す。
pub(super) fn toggle_id(all: &[String], cur: &[String], id: &str, on: bool) -> Vec<String> {
    let mut v: Vec<String> = all.iter().filter(|x| if x.as_str() == id { on } else { cur.contains(x) }).cloned().collect();
    v.extend(cur.iter().filter(|x| !all.contains(x)).cloned());
    v
}

/// 図形の一覧から選ぶ ▼（印の付け外しで欄に足す・外す）。`blocked` の図形は選べない（理由を添える）。
/// 選び直したら、レシピの並び順の id の一覧を返す（一覧にない id は後ろに残す）。
/// 行にカーソルを乗せると、その図形をキャンバスで強調する。
pub(super) fn id_picker(app: &mut VectorMonApp, ui: &mut egui::Ui, cur: &[String], blocked: &[String], blocked_why: &str) -> Option<Vec<String>> {
    let mut out = None;
    let menu = egui::containers::menu::MenuButton::new("▼")
        .config(egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside));
    let (resp, _) = menu.ui(ui, |ui| {
        ui.label(RichText::new("印を付けた図形が入ります").small().color(COLOR_DIM));
        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
            let ents: Vec<(String, String, bool, bool)> =
                app.recipe.entities.iter().map(|e| (e.id.clone(), e.kind.clone(), e.construction, e.hidden)).collect();
            for (i, (id, kind, construction, hidden)) in ents.iter().enumerate() {
                let mut on = cur.contains(id);
                let mut text = format!("{id}  {}", kind_label(kind));
                if *construction {
                    text.push_str("（補助線）");
                }
                if *hidden {
                    text.push_str("（非表示）");
                }
                let is_blocked = blocked.contains(id);
                let r = ui.add_enabled(!is_blocked, egui::Checkbox::new(&mut on, text));
                let r = if is_blocked { r.on_disabled_hover_text(blocked_why) } else { r };
                if r.hovered() {
                    app.highlight.push((i, None));
                }
                if r.changed() {
                    let all: Vec<String> = ents.iter().map(|(x, ..)| x.clone()).collect();
                    out = Some(toggle_id(&all, cur, id, on));
                }
            }
        });
    });
    resp.on_hover_text("図形の一覧から選ぶ");
    out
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
            let blocked = if is_bool { m.cutters.clone() } else { Vec::new() };
            if let Some(ids) = id_picker(app, ui, &m.entities, &blocked, "型の図形です（切られる図形と型の両方にはできません）") {
                if is_bool && ids.is_empty() {
                    // 空にすると「型より前の全部」の意味に変わるので、印の方で切り替えてもらう
                    app.set_status(false, "切られる図形を空にはできません（型より前を全部切るときは、下の印を付けてください）");
                } else {
                    app.edit(None, |r| r.modifiers[mi].entities = ids);
                }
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
                app.set_cut_all_before(mi, all_before);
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
                    if let Some(ids) = id_picker(app, ui, &m.cutters, &m.entities, "切られる図形です（切られる図形と型の両方にはできません）") {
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
            "linear_array" => {
                numrow(app, ui, "個数", "count", m.count.clone(), "1", |m, v| m.count = v);
                numrow(app, ui, "横のずれ", "dx", m.dx.clone(), "0", |m, v| m.dx = v);
                numrow(app, ui, "縦のずれ", "dy", m.dy.clone(), "0", |m, v| m.dy = v);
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

#[cfg(test)]
mod tests {
    use super::toggle_id;

    #[test]
    fn toggling_keeps_shape_order_and_unknown_ids() {
        let all: Vec<String> = ["body", "tab", "badge"].map(String::from).to_vec();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        // 足すと図形の並び順に入る
        assert_eq!(toggle_id(&all, &s(&["badge"]), "body", true), s(&["body", "badge"]));
        // 外す
        assert_eq!(toggle_id(&all, &s(&["body", "badge"]), "badge", false), s(&["body"]));
        // 一覧にない id は消さずに後ろに残す
        assert_eq!(toggle_id(&all, &s(&["nope", "tab"]), "body", true), s(&["body", "tab", "nope"]));
    }
}
