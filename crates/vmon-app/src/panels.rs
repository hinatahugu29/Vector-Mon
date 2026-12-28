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

mod inspector;
mod modifiers;
mod params;

use inspector::*;
use modifiers::*;
use params::*;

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
        "path" => "パス",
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

    section(ui, "名前");
    egui::Grid::new("name_grid").num_columns(2).show(ui, |ui| {
        ui.label("アイコン");
        let name = app.recipe.name.clone();
        if let Some(s) = text_field(ui, "recipe_name", &name, 190.0, "無題") {
            app.edit(None, |r| r.name = s.trim().to_string());
        }
        ui.end_row();
        if let Some(name) = app.set.as_ref().map(|s| s.set.name.clone()) {
            ui.label("セット");
            if let Some(s) = text_field(ui, "set_name", &name, 190.0, "無題") {
                app.rename_set(&s);
            }
            ui.end_row();
        }
    })
    .response
    .on_hover_text("SVG の題名や、保存するときのファイル名の候補に使います。ファイルの名前は変わりません");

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
                let r = ui.scope(|ui| param_row(ui, app, i, prev, next, acts)).response;
                if ui.rect_contains_pointer(r.rect) {
                    acts.hovered = Some(i);
                }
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
    let ParamActs { share, remove, moved, rename, regroup, hovered } = acts;
    if let Some(i) = hovered {
        let name = app.recipe.parameters.0[i].name.clone();
        let hl: Vec<(usize, Option<String>)> = app.param_affects(&name).iter().map(|e| (*e, None)).collect();
        app.highlight.extend(hl);
    }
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
            // 範囲は「変数に」と同じ決め方（値とキャンバスの大きさから）
            app.edit(None, |r| {
                let (min, max, step) = vmon_core::edit::suggest_param_range(r, 1.0, 0.5);
                r.parameters.0.push(Param { name, value: Num::Lit(1.0), min, max, step, group: None })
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
    let sel = app.selection();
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
            let r = ui.selectable_label(sel.contains(&i), text).on_hover_text("Shift+クリックで選択に足す・外す");
            if r.clicked() {
                if ui.input(|inp| inp.modifiers.shift) {
                    action = Some(("toggle", i));
                } else {
                    app.selected = Some(i);
                }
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
        Some(("toggle", i)) => app.toggle_selected(i),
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
        egui::Grid::new("new_c").num_columns(2).show(ui, |ui| {
            let nc = &mut app.new_constraint;
            ui.label("種類");
            egui::ComboBox::from_id_salt("nc_kind")
                .selected_text(nc.kind.clone())
                .show_ui(ui, |ui| {
                    for k in CONSTRAINT_KINDS {
                        ui.selectable_value(&mut nc.kind, k.to_string(), *k);
                    }
                });
            ui.end_row();
            for which in 0..2 {
                ui.label(if which == 0 { "a" } else { "b" });
                let cur = if which == 0 { app.new_constraint.a.clone() } else { app.new_constraint.b.clone() };
                let mut s = cur.clone().unwrap_or_default();
                let mut set: Option<Option<String>> = None;
                ui.horizontal(|ui| {
                    if ui.add(egui::TextEdit::singleline(&mut s).desired_width(140.0).hint_text("例: handle.p1")).changed() {
                        set = Some((!s.trim().is_empty()).then(|| s.trim().to_string()));
                    }
                    if let Some(v) = ref_picker(app, ui, cur.as_deref()) {
                        set = Some(Some(v));
                    }
                });
                if let Some(v) = set {
                    if which == 0 {
                        app.new_constraint.a = v;
                    } else {
                        app.new_constraint.b = v;
                    }
                }
                ui.end_row();
            }
            let nc = &mut app.new_constraint;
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

    checks(app, ui);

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
    if ui
        .button("合成した形をパスにする")
        .on_hover_text("線の輪郭と切り抜きを合わせた形を、1 つのパスの図形（塗り）として足します。選んでいる図形があればその図形だけ、なければ描かれている全部を合成し、元の図形は非表示にします（曲線は折れ線になり、寸法の式はなくなります）")
        .clicked()
    {
        app.merge_to_path();
    }
    ui.horizontal(|ui| {
        let id = ui.scope_id().with("offset_amount");
        let (mut d, mut round) = ui.data_mut(|m| *m.get_temp_mut_or(id, (1.0f64, true)));
        ui.add(egui::DragValue::new(&mut d).speed(0.05).range(-12.0..=12.0).prefix("幅 "));
        ui.checkbox(&mut round, "角を丸く");
        ui.data_mut(|m| m.insert_temp(id, (d, round)));
        if ui
            .button("広げた形を足す")
            .on_hover_text("合成した形（選んでいる図形、なければ全部）を、幅だけ外へ広げた形をパスとして足します。幅が負なら内へ縮めます。元の図形は残ります（足したパスは、元の図形を変えてもついてきません）")
            .clicked()
        {
            app.add_offset_path(d, round);
        }
        if ui
            .button("モディファイアで")
            .on_hover_text("同じ形を「広げた形」モディファイアとして足します。元の図形の寸法を変えると、広げた形もついてきます（幅はモディファイア欄で変えられます）")
            .clicked()
        {
            app.add_offset_modifier(d, round);
        }
    });
    ui.horizontal(|ui| {
        if ui.button("PNG を書き出す...").clicked() {
            app.export_png();
        }
        if ui.button("PNG をコピー").on_hover_text("書き出しと同じ PNG（右の大きさ）を画像としてクリップボードへ。背景は透明です（背景色を決めたレシピはその色）").clicked() {
            app.copy_png(ctx);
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

/// 画素の揃い: 水平・垂直の辺が、指定の大きさで画素の境目に乗っているか（にじまないか）。
/// 拘束の a・b を図形の一覧から選ぶ ▼。図形そのもの・名前付きの点・折れ線の辺を出し、選んだ参照を返す。
fn ref_picker(app: &mut VectorMonApp, ui: &mut egui::Ui, cur: Option<&str>) -> Option<String> {
    let mut out = None;
    let rows: Vec<(usize, String, String, Vec<String>)> = app
        .recipe
        .entities
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let mut pts: Vec<String> = Vec::new();
            if let Some(Ok(ee)) = app.ev.entities.get(i) {
                pts = ee.geom.named_points().into_iter().map(|(n, _)| n).collect();
                if let vmon_core::geom::Geom::Polyline { pts: q, closed } = ee.geom.base() {
                    let n = q.len().saturating_sub(1) + usize::from(*closed && q.len() > 2);
                    pts.extend((0..n).map(|k| format!("s{k}")));
                }
            }
            (i, e.id.clone(), e.kind.clone(), pts)
        })
        .collect();
    let (resp, _) = egui::containers::menu::MenuButton::new("▼").ui(ui, |ui| {
        ui.label(RichText::new("図形・点・辺（s0 は p0→p1 の辺）を選びます").small().color(COLOR_DIM));
        // 窓の下端までに収め、はみ出す分はスクロールで見せる（拘束の欄は左の欄の下の方にあるため）
        let room = (ui.ctx().content_rect().bottom() - ui.cursor().top() - 16.0).clamp(100.0, 300.0);
        egui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
            for (i, id, kind, pts) in &rows {
                let r = ui.selectable_label(cur == Some(id.as_str()), format!("{id}  {}", kind_label(kind)));
                if r.hovered() {
                    app.highlight.push((*i, None));
                }
                if r.clicked() {
                    out = Some(id.clone());
                }
                if pts.is_empty() {
                    continue;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(14.0);
                    for p in pts {
                        let full = format!("{id}.{p}");
                        let r = ui.selectable_label(cur == Some(full.as_str()), RichText::new(p).small().monospace());
                        if r.hovered() {
                            app.highlight.push((*i, (!p.starts_with('s')).then(|| p.clone())));
                        }
                        if r.clicked() {
                            out = Some(full);
                        }
                    }
                });
            }
        });
    });
    resp.on_hover_text("図形の一覧から選ぶ");
    out
}

/// 点検 1 つ分の見出し（たためる）。問題がなければ ✔ と一緒にたたんで出す。
fn check_block(ui: &mut egui::Ui, id: &str, title: &str, problems: usize, status: &str, hover: &str, body: impl FnOnce(&mut egui::Ui)) {
    let (mark, col) = if problems == 0 { ("✔", COLOR_OK) } else { ("●", COLOR_WARN) };
    let head = RichText::new(format!("{title}　{mark} {status}")).color(col);
    let r = egui::CollapsingHeader::new(head).id_salt(id).default_open(problems > 0).show(ui, body);
    r.header_response.on_hover_text(hover);
}

/// 「点検」の欄: 画素の揃い・見た目・範囲の両端・色。見出しに、問題のある点検の数を出す。
fn checks(app: &mut VectorMonApp, ui: &mut egui::Ui) {
    let natural = app.ev.width.max(app.ev.height).round().max(1.0) as u32;
    let size = if app.pixel_size == 0 { natural } else { app.pixel_size };
    let px = vmon_core::pixel::check_pixels(&app.recipe, &app.ev, size);
    let (looks, looks_stale) = {
        let (r, s) = app.looks();
        (r.clone(), s)
    };
    let (ranges, ranges_stale) = {
        let (r, s) = app.ranges();
        (r.clone(), s)
    };
    if ranges_stale || looks_stale {
        // 編集が止まったら作り直すので、そのときにもう一度描く
        ui.ctx().request_repaint_after(crate::app::RANGES_WAIT);
    }
    let colors = vmon_core::color::color_notes(&app.recipe, &app.ev);
    let bad = [px.issues.len() + px.notes.len(), looks.issues.len(), ranges.issues.len(), colors.len()].iter().filter(|n| **n > 0).count();
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("点検").strong().size(15.0));
        let errors = app.ev.error_count();
        if errors > 0 {
            // 形が作れていないところは、下の点検では調べられない
            ui.colored_label(COLOR_BAD, format!("エラーが {errors} 件（左の欄の「診断」）"));
        } else if bad == 0 {
            ui.colored_label(COLOR_OK, "✔ 気になるところなし");
        } else {
            ui.colored_label(COLOR_WARN, format!("{bad} 種類の点検に注意があります"));
        }
    });
    ui.separator();
    pixel_check(app, ui, px, natural, size);
    looks_check(app, ui, looks, looks_stale);
    ranges_check(app, ui, ranges, ranges_stale);
    if !colors.is_empty() {
        check_block(ui, "chk_color", "色", colors.len(), &format!("注意 {}", colors.len()), "固定色の、明るい背景・暗い背景でのコントラスト（3:1 未満）を調べます", |ui| {
            for n in &colors {
                ui.label(RichText::new(n).color(COLOR_WARN).small());
            }
        });
    }
}

/// 点検の行: 乗せると図形を強調し、押すと選ぶ。
fn issue_row(app: &mut VectorMonApp, ui: &mut egui::Ui, text: String, col: egui::Color32, ents: &[usize]) {
    let r = ui.add(egui::Label::new(RichText::new(text).color(col).small()).sense(egui::Sense::click()));
    if ents.is_empty() {
        return;
    }
    if r.hovered() {
        for &e in ents {
            app.highlight.push((e, None));
        }
    }
    if r.on_hover_text("クリックで選択").clicked() {
        app.set_selection(ents, Some(ents[0]));
    }
}

fn ranges_check(app: &mut VectorMonApp, ui: &mut egui::Ui, rep: vmon_core::ranges::RangeReport, stale: bool) {
    if rep.checked == 0 {
        return;
    }
    let hover = format!(
        "数値のパラメータを 1 つずつ min・max にして作り直し、今の値では出ていないエラー・消える図形・満たさなくなる拘束・見た目の問題を探します（{} 通り）。ほかのパラメータは今の値のままで、同時に端へ寄せた組み合わせは調べません",
        rep.checked
    );
    let status = if rep.issues.is_empty() { "両端でも崩れない".to_string() } else { format!("崩れる端 {}", rep.issues.len()) };
    let status = if stale { format!("{status}（作り直し待ち）") } else { status };
    check_block(ui, "chk_ranges", "範囲の両端", rep.issues.len(), &status, &hover, |ui| {
        let mut last: Option<(String, vmon_core::ranges::End)> = None;
        for issue in &rep.issues {
            if last.as_ref() != Some(&(issue.param.clone(), issue.end)) {
                last = Some((issue.param.clone(), issue.end));
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} = {}（{}）", issue.param, vmon_core::recipe::fmt_num(issue.value), issue.end.label()))
                            .color(COLOR_WARN)
                            .small()
                            .strong(),
                    );
                    if ui.small_button("その値にしてみる").on_hover_text("パラメータをこの値にします。Ctrl+Z で戻せます").clicked() {
                        app.try_param_value(&issue.param, issue.value);
                    }
                });
            }
            issue_row(app, ui, format!("  {}", issue.message), COLOR_WARN, issue.entity.as_slice());
        }
    });
}

fn looks_check(app: &mut VectorMonApp, ui: &mut egui::Ui, rep: vmon_core::looks::LookReport, stale: bool) {
    if rep.pairs_skipped {
        ui.label(RichText::new(vmon_core::looks::PAIRS_SKIPPED).color(COLOR_DIM).small());
    }
    let status = if rep.issues.is_empty() { "崩れて見える形なし".to_string() } else { format!("気になる形 {}", rep.issues.len()) };
    let status = if stale { format!("{status}（作り直し待ち）") } else { status };
    let hover = "線幅の分の太さまで含めて、団子（線だけの小さい円）・キャンバスからのはみ出し・線のくっつき・浮いた端・少しだけ越えた端を探します。「1 px」はキャンバスの長辺を 24 としたときの 1 です。補助線と切り抜きの型は調べません";
    check_block(ui, "chk_looks", "見た目の点検", rep.issues.len(), &status, hover, |ui| {
        for issue in &rep.issues {
            let mut v = vec![issue.entity];
            v.extend(issue.other);
            issue_row(app, ui, format!("[{}] {}", issue.kind.label(), issue.message), COLOR_WARN, &v);
        }
    });
}

fn pixel_check(app: &mut VectorMonApp, ui: &mut egui::Ui, rep: vmon_core::pixel::PixelReport, natural: u32, size: u32) {
    let n = rep.issues.len() + rep.notes.len();
    let mut status = if n == 0 { format!("{size} px でにじむ辺なし") } else { format!("{size} px でにじむ図形 {}", rep.issues.len()) };
    if !rep.curve_issues.is_empty() {
        status.push_str(&format!("（曲線の端 {}）", rep.curve_issues.len()));
    }
    let hover = "水平・垂直の辺（線なら中心 ± 線幅/2、塗りなら縁）が、その大きさで整数の画素位置に来るかを調べます。斜めの線は対象外です。曲線は、接線が水平・垂直になる端（円の上下左右など）を目安として下に分けて出します";
    check_block(ui, "chk_pixel", "画素の揃い", n, &status, hover, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("大きさ").small());
            egui::ComboBox::from_id_salt("pixel_size")
                .selected_text(if app.pixel_size == 0 { format!("{natural} px（キャンバスと同じ）") } else { format!("{size} px") })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut app.pixel_size, 0, format!("{natural} px（キャンバスと同じ）"));
                    for s in [16, 20, 24, 32, 48] {
                        ui.selectable_value(&mut app.pixel_size, s, format!("{s} px"));
                    }
                });
        });
        for n in &rep.notes {
            ui.label(RichText::new(n).color(COLOR_WARN).small());
        }
        for issue in &rep.issues {
            issue_row(app, ui, format!("{}: {}", issue.id, issue.message), COLOR_WARN, &[issue.entity]);
        }
        if !rep.curve_issues.is_empty() {
            ui.label(RichText::new(format!("曲線の端（目安） {}", rep.curve_issues.len())).color(COLOR_DIM).small())
                .on_hover_text("円の上下左右のように、曲線の接線が水平・垂直になるところ。ここが画素の境目からずれると、その近くが少しぼやけます。辺ほどはっきりにじまないので、気になるときだけ直します");
            for issue in &rep.curve_issues {
                issue_row(app, ui, format!("{}: {}", issue.id, issue.message), COLOR_DIM, &[issue.entity]);
            }
        }
    });
}

