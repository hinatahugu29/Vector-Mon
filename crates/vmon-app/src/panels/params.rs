//! パラメータ欄の 1 行（名前・値・スライダー・並べ替え・見出し・共通）。

use super::*;

/// パラメータ欄の行で押されたもの（描き終えてからまとめて当てる）。
#[derive(Default)]
pub(super) struct ParamActs {
    pub(super) share: Option<(String, bool)>,
    pub(super) remove: Option<usize>,
    pub(super) moved: Option<(usize, usize)>,
    pub(super) rename: Option<(String, String)>,
    /// (パラメータの番号, 新しい見出し)
    pub(super) regroup: Option<(usize, Option<String>)>,
}

/// パラメータ 1 行（名前・値・並べ替え・削除と、スライダー）。`prev` `next` は同じ見出しの中の前後。
pub(super) fn param_row(ui: &mut egui::Ui, app: &mut VectorMonApp, i: usize, prev: Option<usize>, next: Option<usize>, acts: &mut ParamActs) {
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
                // 範囲の外の値を入力したら、範囲をその値まで広げる（スクロール・ドラッグは範囲内に止まる）
                let mut widened = None;
                app.edit(gesture.then_some(key.as_str()), |r| widened = r.parameters.0[i].set_value_widening(n));
                if let Some(m) = widened {
                    app.set_status(true, format!("${} の範囲を広げました（{m}）", prm.name));
                }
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
