//! キャンバス: 表示（tiny-skia で描いたテクスチャ＋ガイド類）とマウス操作。

use eframe::egui::{
    self, Color32, CursorIcon, PointerButton, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2, pos2, vec2,
};
use vmon_core::edit::{DragResult, Handle, drag_handle, drag_params, entity_from_drag, handles, hit_test, move_entity, snap};
use vmon_core::geom::Geom;
use vmon_core::geom::{Affine, P, p};
use vmon_core::render::{RenderOptions, render_view};
use vmon_core::recipe::{Entity, Num};
use vmon_core::{Evaluation, Recipe};

use crate::app::{BG_DARK, BG_LIGHT, FG_ON_DARK, FG_ON_LIGHT, VectorMonApp};

pub enum Drag {
    Handle {
        handle: Handle,
        start: Recipe,
        start_ev: Evaluation,
        press: Pos2,
        moved: bool,
        last: DragResult,
    },
    Body {
        entity: usize,
        start_world: P,
        start: Recipe,
        start_ev: Evaluation,
        press: Pos2,
        moved: bool,
        last: DragResult,
    },
    /// 作図ツールで新しい図形を描いている途中（a → b）。
    Create { kind: &'static str, a: P, b: P },
}

/// キャンバスのツール。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Line,
    Rect,
    Circle,
    /// クリックで頂点を置く（ダブルクリック・Enter で確定、Esc で取り消し）。
    Polyline,
    /// 3 点（始点・通過点・終点）をクリックして円弧。
    Arc3,
}

impl Tool {
    pub const ALL: [(Tool, &'static str, &'static str); 6] = [
        (Tool::Select, "選択", "V"),
        (Tool::Line, "直線", "L"),
        (Tool::Rect, "矩形", "R"),
        (Tool::Circle, "円", "C"),
        (Tool::Polyline, "折れ線", "P"),
        (Tool::Arc3, "円弧 3 点", "A"),
    ];
    /// クリックで点を置いていくツールか。
    pub fn is_click_tool(self) -> bool {
        matches!(self, Tool::Polyline | Tool::Arc3)
    }
    fn kind(self) -> Option<&'static str> {
        match self {
            Tool::Select | Tool::Polyline | Tool::Arc3 => None,
            Tool::Line => Some("line"),
            Tool::Rect => Some("rect"),
            Tool::Circle => Some("circle"),
        }
    }
}

pub struct CanvasState {
    zoom: f32,
    pan: Vec2,
    pub tool: Tool,
    /// このドラッグ中に Shift が押されたか（押したら離すまでパラメータ調整のまま）
    param_mode: bool,
    /// ツール帯の切り替え。オンなら Shift なしでもパラメータ調整ドラッグになる
    pub param_lock: bool,
    pub drag: Option<Drag>,
    pub hover_world: Option<P>,
    /// 折れ線・3 点円弧のツールで置いた点。
    pub clicks: Vec<P>,
    texture: Option<egui::TextureHandle>,
    tex_key: Option<(u64, [i32; 4], u32, bool)>,
}

impl Default for CanvasState {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: Vec2::ZERO,
            tool: Tool::Select,
            param_mode: false,
            param_lock: false,
            drag: None,
            hover_world: None,
            clicks: Vec::new(),
            texture: None,
            tex_key: None,
        }
    }
}

impl CanvasState {
    pub fn reset_view(&mut self) {
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }
}

const ACCENT: Color32 = Color32::from_rgb(56, 189, 248);
const EXPR: Color32 = Color32::from_rgb(251, 146, 60);
const PAD_GUIDE: Color32 = Color32::from_rgb(236, 72, 153);

struct View {
    origin: Pos2,
    scale: f32,
}

impl View {
    fn to_screen(&self, q: P) -> Pos2 {
        pos2(self.origin.x + q.x as f32 * self.scale, self.origin.y + q.y as f32 * self.scale)
    }
    fn to_world(&self, s: Pos2) -> P {
        p(
            ((s.x - self.origin.x) / self.scale) as f64,
            ((s.y - self.origin.y) / self.scale) as f64,
        )
    }
}

pub fn show_canvas(app: &mut VectorMonApp, ui: &mut egui::Ui) {
    let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let (w, h) = (app.ev.width as f32, app.ev.height as f32);
    let base = ((rect.width() / w).min(rect.height() / h) * 0.88).max(1.0);
    let make_view = |zoom: f32, pan: Vec2| {
        let scale = base * zoom;
        View {
            origin: rect.center() + pan - vec2(w, h) * scale / 2.0,
            scale,
        }
    };

    // ズーム（カーソル位置を中心に）
    if response.hovered() {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let factor = if (pinch - 1.0).abs() > 1e-4 {
            pinch
        } else if scroll.abs() > 0.0 {
            (1.0 + scroll * 0.0022).clamp(0.75, 1.35)
        } else {
            1.0
        };
        if (factor - 1.0).abs() > 1e-4 {
            let old = make_view(app.canvas.zoom, app.canvas.pan);
            let anchor = ui.input(|i| i.pointer.hover_pos()).unwrap_or(rect.center());
            let world = old.to_world(anchor);
            let new_zoom = (app.canvas.zoom * factor).clamp(0.25, 40.0);
            let new_scale = base * new_zoom;
            let new_origin = anchor - vec2(world.x as f32, world.y as f32) * new_scale;
            app.canvas.zoom = new_zoom;
            app.canvas.pan = new_origin - rect.center() + vec2(w, h) * new_scale / 2.0;
        }
    }
    if response.double_clicked_by(PointerButton::Middle) {
        app.canvas.reset_view();
    }
    let space = ui.input(|i| i.key_down(egui::Key::Space));
    let middle = ui.input(|i| i.pointer.button_down(PointerButton::Middle));
    let primary_down = ui.input(|i| i.pointer.primary_down());
    let panning = (response.hovered() || response.dragged()) && (middle || (space && primary_down));
    if panning {
        app.canvas.pan += ui.input(|i| i.pointer.delta());
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }

    let view = make_view(app.canvas.zoom, app.canvas.pan);
    let painter = ui.painter_at(rect);
    let dark = app.settings.dark_canvas;
    let canvas_rect = Rect::from_min_max(view.to_screen(p(0.0, 0.0)), view.to_screen(p(w as f64, h as f64)));
    let paper = if dark { BG_DARK } else { BG_LIGHT };
    painter.rect_filled(canvas_rect, 0.0, Color32::from_rgb(paper[0], paper[1], paper[2]));

    // グリッド
    let grid_col = if dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 22)
    } else {
        Color32::from_rgba_unmultiplied(0, 0, 0, 22)
    };
    if app.settings.show_grid && view.scale >= 5.0 {
        let step = if view.scale >= 40.0 { 0.5 } else { 1.0 };
        let mut x = 0.0;
        while x <= w + 1e-3 {
            let major = (x % 4.0).abs() < 1e-3;
            let col = if major { grid_col.gamma_multiply(2.2) } else { grid_col };
            let a = view.to_screen(p(x as f64, 0.0));
            let b = view.to_screen(p(x as f64, h as f64));
            painter.line_segment([a, b], Stroke::new(1.0, col));
            x += step;
        }
        let mut y = 0.0;
        while y <= h + 1e-3 {
            let major = (y % 4.0).abs() < 1e-3;
            let col = if major { grid_col.gamma_multiply(2.2) } else { grid_col };
            let a = view.to_screen(p(0.0, y as f64));
            let b = view.to_screen(p(w as f64, y as f64));
            painter.line_segment([a, b], Stroke::new(1.0, col));
            y += step;
        }
    }

    // アイコン本体（書き出しと同じ描画経路）
    let visible = canvas_rect.intersect(rect);
    if visible.width() >= 1.0 && visible.height() >= 1.0 {
        let ppp = ui.ctx().pixels_per_point();
        let pw = ((visible.width() * ppp).round() as u32).clamp(1, 4096);
        let ph = ((visible.height() * ppp).round() as u32).clamp(1, 4096);
        let key = (
            app.rev,
            [
                (view.origin.x * 4.0) as i32,
                (view.origin.y * 4.0) as i32,
                (visible.min.x * 4.0) as i32,
                (visible.min.y * 4.0) as i32,
            ],
            (view.scale * 1000.0) as u32 ^ (pw << 16) ^ ph,
            dark,
        );
        if app.canvas.tex_key != Some(key) {
            let sx = view.scale as f64 * pw as f64 / visible.width() as f64;
            let sy = view.scale as f64 * ph as f64 / visible.height() as f64;
            let t = Affine([
                sx,
                0.0,
                0.0,
                sy,
                (view.origin.x - visible.min.x) as f64 * pw as f64 / visible.width() as f64,
                (view.origin.y - visible.min.y) as f64 * ph as f64 / visible.height() as f64,
            ]);
            let opts = RenderOptions::from_eval(&app.ev, if dark { FG_ON_DARK } else { FG_ON_LIGHT });
            if let Some(rgba) = render_view(&app.ev, pw, ph, t, &opts) {
                let img = egui::ColorImage::from_rgba_premultiplied([pw as usize, ph as usize], &rgba);
                match &mut app.canvas.texture {
                    Some(tex) => tex.set(img, egui::TextureOptions::LINEAR),
                    None => {
                        app.canvas.texture =
                            Some(ui.ctx().load_texture("canvas", img, egui::TextureOptions::LINEAR));
                    }
                }
                app.canvas.tex_key = Some(key);
            }
        }
        if let Some(tex) = &app.canvas.texture {
            painter.image(
                tex.id(),
                visible,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    }

    // 余白ガイドとキャンバス枠
    let pad = app.ev.padding as f32;
    if pad > 0.0 && pad * 2.0 < w.min(h) {
        let g = Rect::from_min_max(
            view.to_screen(p(pad as f64, pad as f64)),
            view.to_screen(p((w - pad) as f64, (h - pad) as f64)),
        );
        let pts = [g.left_top(), g.right_top(), g.right_bottom(), g.left_bottom(), g.left_top()];
        painter.extend(Shape::dashed_line(&pts, Stroke::new(1.0, PAD_GUIDE.gamma_multiply(0.8)), 6.0, 4.0));
    }
    painter.rect_stroke(canvas_rect, 0.0, Stroke::new(1.0, Color32::from_gray(110)), StrokeKind::Outside);

    // 作図補助線・選択の輪郭
    let tol = 0.5 / view.scale as f64;
    let selected = app.selected;
    for item in &app.ev.scene {
        let is_sel = Some(item.entity) == selected;
        if !(item.construction && app.settings.show_construction) && !item.cutter && !is_sel {
            continue;
        }
        for (pts, closed) in item.geom.flatten(tol) {
            let mut sp: Vec<Pos2> = pts.iter().map(|q| view.to_screen(item.transform.apply(*q))).collect();
            if closed && let Some(f) = sp.first().copied() {
                sp.push(f);
            }
            if is_sel {
                let col = if item.copy { ACCENT.gamma_multiply(0.45) } else { ACCENT };
                painter.add(Shape::line(sp, Stroke::new(1.5, col)));
            } else if item.cutter {
                // 切り抜きの型（描かれない）は桃色の破線
                let col = Color32::from_rgb(244, 114, 182);
                painter.extend(Shape::dashed_line(&sp, Stroke::new(1.0, col), 3.0, 3.0));
            } else {
                let col = Color32::from_rgb(45, 212, 191);
                painter.extend(Shape::dashed_line(&sp, Stroke::new(1.0, col), 5.0, 4.0));
            }
        }
    }

    // 合成後の輪郭（輪郭 SVG で書き出される形）
    if app.settings.show_outline {
        let col = Color32::from_rgb(249, 115, 22);
        let contours: Vec<Vec<Pos2>> = app
            .outline()
            .shapes
            .iter()
            .flatten()
            .map(|c| c.iter().map(|q| view.to_screen(p(q[0], q[1]))).collect())
            .collect();
        for mut sp in contours {
            if let Some(f) = sp.first().copied() {
                sp.push(f);
            }
            painter.add(Shape::line(sp, Stroke::new(1.2, col)));
        }
    }

    // 拘束一覧で指している拘束の参照（図形を黄色、点を丸で）
    let hl_col = Color32::from_rgb(250, 204, 21);
    for (ent, pt) in &app.highlight {
        for item in app.ev.scene.iter().filter(|s| s.entity == *ent && !s.copy) {
            for (pts, closed) in item.geom.flatten(tol) {
                let mut sp: Vec<Pos2> = pts.iter().map(|q| view.to_screen(item.transform.apply(*q))).collect();
                if closed && let Some(f) = sp.first().copied() {
                    sp.push(f);
                }
                painter.add(Shape::line(sp, Stroke::new(2.5, hl_col)));
            }
        }
        if let Some(name) = pt
            && let Some(Ok(ee)) = app.ev.entities.get(*ent)
            && let Some(q) = ee.geom.point(name)
        {
            painter.circle_stroke(view.to_screen(q), 6.0, Stroke::new(2.0, hl_col));
        }
    }

    // 代表点
    let hs = selected.map(|s| handles(&app.recipe, &app.ev, s)).unwrap_or_default();
    let hover = ui.input(|i| i.pointer.hover_pos()).filter(|h| rect.contains(*h));
    app.canvas.hover_world = hover.map(|h| view.to_world(h));
    let hovered_handle = hover.and_then(|hp| {
        hs.iter()
            .filter(|h| view.to_screen(h.pos).distance(hp) <= 8.0)
            .min_by(|a, b| {
                view.to_screen(a.pos)
                    .distance(hp)
                    .total_cmp(&view.to_screen(b.pos).distance(hp))
            })
            .cloned()
    });
    for h in &hs {
        let c = view.to_screen(h.pos);
        let hot = hovered_handle.as_ref().is_some_and(|hh| hh.name == h.name);
        let r = if hot { 6.0 } else { 4.5 };
        let (fill, stroke) = if h.fully_locked() {
            (Color32::from_gray(90), EXPR)
        } else if !h.locked.is_empty() {
            (EXPR, Color32::WHITE)
        } else {
            (Color32::WHITE, ACCENT)
        };
        let rr = Rect::from_center_size(c, Vec2::splat(r * 2.0));
        painter.rect_filled(rr, 1.0, fill);
        painter.rect_stroke(rr, 1.0, Stroke::new(1.5, stroke), StrokeKind::Middle);
    }
    if let Some(h) = &hovered_handle {
        let mut tip = format!("{}.{}", app.recipe.entities[h.entity].id, h.name);
        if !h.locked.is_empty() {
            tip.push_str(&format!("  式で固定: {}", h.locked.join(", ")));
            let deps = vmon_core::edit::param_dependencies(&app.recipe, h.entity, &h.keys);
            if !deps.is_empty() {
                let names: Vec<String> = deps.iter().map(|d| format!("${d}")).collect();
                tip.push_str(&format!("\nShift+ドラッグで {} を調整", names.join(", ")));
            }
        }
        painter.text(
            view.to_screen(h.pos) + vec2(10.0, -10.0),
            egui::Align2::LEFT_BOTTOM,
            tip,
            egui::FontId::proportional(12.0),
            Color32::from_rgb(226, 232, 240),
        );
    }

    // 作図中のプレビュー
    if let Some(Drag::Create { kind, a, b }) = &app.canvas.drag {
        let g = match *kind {
            "line" => Geom::Line { a: *a, b: *b },
            "rect" => Geom::Rect { x: a.x.min(b.x), y: a.y.min(b.y), w: (b.x - a.x).abs(), h: (b.y - a.y).abs(), r: 0.0 },
            _ => Geom::Circle { c: *a, r: a.dist(*b) },
        };
        for (pts, closed) in g.flatten(tol) {
            let mut sp: Vec<Pos2> = pts.iter().map(|q| view.to_screen(*q)).collect();
            if closed && let Some(f) = sp.first().copied() {
                sp.push(f);
            }
            painter.add(Shape::line(sp, Stroke::new(1.5, ACCENT)));
        }
        painter.text(
            view.to_screen(*b) + vec2(10.0, 10.0),
            egui::Align2::LEFT_TOP,
            format!("{} , {}", vmon_core::recipe::fmt_num(b.x), vmon_core::recipe::fmt_num(b.y)),
            egui::FontId::monospace(12.0),
            ACCENT,
        );
    }

    // 折れ線・3 点円弧の途中（置いた点とカーソルまで）
    if app.canvas.tool.is_click_tool() && !app.canvas.clicks.is_empty() {
        let alt0 = ui.input(|i| i.modifiers.alt);
        let snap0 = if alt0 || app.settings.snap <= 0.0 { None } else { Some(app.settings.snap) };
        let mut pts = app.canvas.clicks.clone();
        if let Some(w) = app.canvas.hover_world {
            pts.push(p(snap_v(w.x, snap0), snap_v(w.y, snap0)));
        }
        let g = match (app.canvas.tool, pts.len()) {
            (Tool::Arc3, 3) => vmon_core::geom::arc_through(pts[0], pts[1], pts[2]).map(|(c, r, start, end)| Geom::Arc { c, r, start, end }),
            _ => Some(Geom::Polyline { pts: pts.clone(), closed: false }),
        };
        if let Some(g) = g {
            for (q, _) in g.flatten(tol) {
                painter.add(Shape::line(q.iter().map(|q| view.to_screen(*q)).collect(), Stroke::new(1.5, ACCENT)));
            }
        }
        for q in &app.canvas.clicks {
            painter.circle_filled(view.to_screen(*q), 3.5, ACCENT);
        }
        let hint = match app.canvas.tool {
            Tool::Arc3 => ["始点", "通過点", "終点"].get(app.canvas.clicks.len()).copied().unwrap_or(""),
            _ => "ダブルクリック・Enter で確定 / 最初の点で閉じる / Esc で取り消し",
        };
        if let Some(w) = app.canvas.hover_world {
            painter.text(view.to_screen(w) + vec2(12.0, 12.0), egui::Align2::LEFT_TOP, hint, egui::FontId::proportional(12.0), ACCENT);
        }
    }
    // 2 つ目の選択（関係を付ける相手）
    if let Some(j) = app.selected2 {
        let col = Color32::from_rgb(167, 139, 250);
        for item in app.ev.scene.iter().filter(|s| s.entity == j && !s.copy) {
            for (pts, closed) in item.geom.flatten(tol) {
                let mut sp: Vec<Pos2> = pts.iter().map(|q| view.to_screen(item.transform.apply(*q))).collect();
                if closed && let Some(f) = sp.first().copied() {
                    sp.push(f);
                }
                painter.add(Shape::line(sp, Stroke::new(2.5, col)));
            }
        }
    }

    // ---- マウス操作 ----
    if panning || space {
        return;
    }
    let alt = ui.input(|i| i.modifiers.alt);
    let snap = if alt || app.settings.snap <= 0.0 { None } else { Some(app.settings.snap) };
    let pressed = ui.input(|i| i.pointer.primary_pressed());
    if pressed && response.hovered() && let Some(hp) = hover {
        app.canvas.param_mode = false;
        let world = view.to_world(hp);
        let ctrl = ui.input(|i| i.modifiers.command);
        if app.canvas.tool.is_click_tool() {
            let q = p(snap_v(world.x, snap), snap_v(world.y, snap));
            // ダブルクリックの 2 回目は同じ点なので足さない（確定は下の double_clicked で）
            if !app.canvas.clicks.last().is_some_and(|l| l.dist(q) < 1e-9) {
                app.canvas.clicks.push(q);
            }
            if app.canvas.tool == Tool::Arc3 && app.canvas.clicks.len() >= 3 {
                finish_click_tool(app);
            }
        } else if ctrl && app.canvas.tool == Tool::Select && app.selected.is_some() {
            // Ctrl+クリック: 2 つ目の図形（関係を付ける相手）
            let tol = 6.0 / view.scale as f64;
            let hit = hit_test(&app.ev, world, tol, app.settings.show_construction);
            app.selected2 = hit.filter(|h| Some(*h) != app.selected);
        } else if let Some(kind) = app.canvas.tool.kind() {
            let a = p(snap_v(world.x, snap), snap_v(world.y, snap));
            app.canvas.drag = Some(Drag::Create { kind, a, b: a });
        } else if let Some(h) = hovered_handle.clone() {
            app.canvas.drag = Some(Drag::Handle {
                handle: h,
                start: app.recipe.clone(),
                start_ev: app.ev.clone(),
                press: hp,
                moved: false,
                last: DragResult::default(),
            });
        } else {
            let tol = 6.0 / view.scale as f64;
            let hit = hit_test(&app.ev, world, tol, app.settings.show_construction);
            app.selected = hit;
            app.selected2 = None;
            if let Some(entity) = hit {
                app.canvas.drag = Some(Drag::Body {
                    entity,
                    start_world: world,
                    start: app.recipe.clone(),
                    start_ev: app.ev.clone(),
                    press: hp,
                    moved: false,
                    last: DragResult::default(),
                });
            }
        }
    }

    if app.canvas.tool == Tool::Polyline && response.double_clicked() && app.canvas.clicks.len() >= 2 {
        finish_click_tool(app);
    }

    if primary_down {
        app.canvas.param_mode |= app.canvas.param_lock || ui.input(|i| i.modifiers.shift);
        let shift = app.canvas.param_mode;
        if let (Some(drag), Some(pos)) = (app.canvas.drag.as_mut(), ui.input(|i| i.pointer.interact_pos())) {
            let world = view.to_world(pos);
            let mut param_msg: Option<(bool, String)> = None;
            // Shift: 代表点の式が依存しているパラメータを動かす（式は残す）
            let mut by_params = |r: &mut Recipe, start: &Recipe, entity: usize, name: &str, to: P, last: &mut DragResult| {
                *last = DragResult::default();
                match drag_params(r, start, entity, name, to) {
                    Ok(ch) => {
                        let s: Vec<String> = ch
                            .iter()
                            .map(|(n, v)| format!("${n}={}", vmon_core::recipe::fmt_num(*v)))
                            .collect();
                        param_msg = Some((true, if s.is_empty() { "パラメータ調整: 変化なし".into() } else { format!("パラメータ調整: {}", s.join(", ")) }));
                    }
                    Err(m) => param_msg = Some((false, m)),
                }
            };
            let new_recipe = match drag {
                Drag::Handle { handle, start, start_ev, press, moved, last } => {
                    *moved |= press.distance(pos) > 2.0;
                    if !*moved {
                        None
                    } else {
                        let mut r = start.clone();
                        if shift {
                            by_params(&mut r, start, handle.entity, &handle.name, world, last);
                        } else {
                            *last = drag_handle(&mut r, start_ev, handle, world, snap);
                        }
                        Some(r)
                    }
                }
                Drag::Create { b, .. } => {
                    *b = p(snap_v(world.x, snap), snap_v(world.y, snap));
                    None
                }
                Drag::Body { entity, start_world, start, start_ev, press, moved, last } => {
                    *moved |= press.distance(pos) > 2.0;
                    if !*moved {
                        None
                    } else {
                        let mut r = start.clone();
                        let d = p(world.x - start_world.x, world.y - start_world.y);
                        if shift {
                            if let Some(h0) = handles(start, start_ev, *entity).into_iter().next() {
                                let to = p(h0.pos.x + d.x, h0.pos.y + d.y);
                                by_params(&mut r, start, *entity, &h0.name, to, last);
                            }
                        } else {
                            *last = move_entity(&mut r, start_ev, *entity, d, snap);
                        }
                        Some(r)
                    }
                }
            };
            if let Some(r) = new_recipe {
                app.edit(Some("canvas-drag"), |cur| *cur = r);
            }
            if let Some((ok, m)) = param_msg {
                app.set_status(ok, m);
            }
        }
    } else if let Some(drag) = app.canvas.drag.take() {
        let (entity, last, moved) = match drag {
            Drag::Handle { handle, last, moved, .. } => (handle.entity, last, moved),
            Drag::Body { entity, last, moved, .. } => (entity, last, moved),
            Drag::Create { kind, a, b } => {
                let id = app.recipe.fresh_id(kind);
                match entity_from_drag(kind, id.clone(), a, b) {
                    Some(e) => {
                        app.edit(None, |r| r.entities.push(e));
                        app.selected = Some(app.recipe.entities.len() - 1);
                        app.canvas.tool = Tool::Select;
                        app.set_status(true, format!("図形「{id}」を追加しました（値は数値です。インスペクタで式に書き換えられます）"));
                    }
                    None => app.set_status(false, "小さすぎるため図形を作りませんでした（ドラッグして大きさを決めます）"),
                }
                return;
            }
        };
        if moved {
            let id = app.recipe.entities.get(entity).map(|e| e.id.clone()).unwrap_or_default();
            let mut blocked = last.blocked.clone();
            blocked.dedup();
            let blocked_msg = (!blocked.is_empty()).then(|| {
                format!(
                    "「{id}」の {} は式で決まっているため動かしていません（インスペクタの「数値に固定」で外せます）",
                    blocked.join(", ")
                )
            });
            if let Some(m) = &blocked_msg {
                app.set_status(false, m.clone());
            }
            if app.settings.auto_solve && !app.recipe.constraints.is_empty() && !last.changed.is_empty() {
                let pinned: Vec<(usize, String)> = last.changed.iter().map(|k| (entity, k.clone())).collect();
                let unsatisfied = app
                    .ev
                    .constraints
                    .iter()
                    .any(|c| c.state == vmon_core::constraints::ConstraintState::Violated);
                if unsatisfied {
                    app.solve_now(&pinned);
                    // 両方の理由を残す
                    if let (Some(m), Some((ok, s, _))) = (blocked_msg, app.status.clone()) {
                        app.set_status(ok, format!("{s} / {m}"));
                    }
                }
            }
        }
    }

    if response.hovered() {
        let cursor = if app.canvas.drag.is_some() {
            CursorIcon::Grabbing
        } else if app.canvas.tool != Tool::Select || hovered_handle.is_some() {
            CursorIcon::Crosshair
        } else {
            CursorIcon::Default
        };
        ui.ctx().set_cursor_icon(cursor);
    }
}

fn snap_v(v: f64, step: Option<f64>) -> f64 {
    snap(v, step)
}

/// 折れ線・3 点円弧のツールで置いた点から図形を作る（足りなければ何もしない）。
pub fn finish_click_tool(app: &mut VectorMonApp) {
    let pts = std::mem::take(&mut app.canvas.clicks);
    let e = match app.canvas.tool {
        Tool::Polyline => {
            let mut pts = pts;
            pts.dedup_by(|a, b| a.dist(*b) < 1e-9);
            if pts.len() < 2 {
                app.set_status(false, "折れ線は 2 点以上置いてください（ダブルクリック・Enter で確定）");
                return;
            }
            // 最後の点を最初の点に重ねたら閉じた折れ線
            let closed = pts.len() >= 4 && pts[0].dist(*pts.last().unwrap()) < 1e-9;
            if closed {
                pts.pop();
            }
            let id = app.recipe.fresh_id("polyline");
            let mut e = Entity::new_default("polyline", id);
            e.points = Some(pts.iter().map(|q| [Num::lit(q.x), Num::lit(q.y)]).collect());
            e.closed = closed;
            e
        }
        Tool::Arc3 => {
            let [a, m, b] = [pts[0], pts[1], pts[2]];
            let Some((c, r, start, end)) = vmon_core::geom::arc_through(a, m, b) else {
                app.set_status(false, "3 点が一直線上にあるため円弧を作れません");
                return;
            };
            let id = app.recipe.fresh_id("arc");
            let mut e = Entity::new_default("arc", id);
            e.cx = Some(Num::lit(c.x));
            e.cy = Some(Num::lit(c.y));
            e.r = Some(Num::lit(r));
            e.start = Some(Num::lit(start));
            e.end = Some(Num::lit(end));
            e
        }
        _ => return,
    };
    let id = e.id.clone();
    app.edit(None, |r| r.entities.push(e));
    app.selected2 = None;
    app.selected = Some(app.recipe.entities.len() - 1);
    app.canvas.tool = Tool::Select;
    app.set_status(true, format!("図形「{id}」を追加しました"));
}
