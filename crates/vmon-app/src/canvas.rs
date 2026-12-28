//! キャンバス: 表示（tiny-skia で描いたテクスチャ＋ガイド類）とマウス操作。

use eframe::egui::{
    self, Color32, CursorIcon, PointerButton, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2, pos2, vec2,
};
use vmon_core::edit::{DragResult, Handle, HandleKind, STAR_INNER, STAR_SIDES, SnapKind, SnapTarget, drag_handle, drag_params, entity_from_drag, handles, hit_test, move_entity, snap, snap_targets_except};
use vmon_core::snap::{SnapScene, snap_scene};
use vmon_core::geom::Geom;
use vmon_core::geom::{Affine, P, lock_angle, p, round_radius, square_corner};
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
        /// 一緒に動かすほかの図形（まとめて選んでいるとき）。
        group: Vec<usize>,
        /// Shift で押した（動かさずに離したら選択に足す・外す）。
        toggle: bool,
    },
    /// 何もないところからの範囲選択（a → b、ワールド座標）。`add` なら今の選択に足す。
    Marquee { a: P, b: P, add: bool },
    /// 作図ツールで新しい図形を描いている途中（a → b）。
    Create { kind: &'static str, a: P, b: P },
    /// ペンツールで置いた節点から、ドラッグで取っ手を引き出している途中（`idx` 番目の節点、押した位置）。
    Pen { idx: usize, press: Pos2 },
}

/// キャンバスのツール。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Line,
    Rect,
    Circle,
    /// 中心から角へドラッグして楕円。
    Ellipse,
    /// 中心から最初の頂点へドラッグして正多角形。
    Polygon,
    /// 中心から外側の頂点へドラッグして星（角 5 つ）。
    Star,
    /// クリックで頂点を置く（ダブルクリック・Enter で確定、Esc で取り消し）。
    Polyline,
    /// 3 点（始点・通過点・終点）をクリックして円弧。
    Arc3,
    /// クリックした点を通るなめらかな曲線（パス）。確定・閉じ方は折れ線と同じ。
    Curve,
    /// ペン: クリックで角の節点、押してドラッグで取っ手のあるなめらかな節点。最初の節点を押すと閉じる。
    Pen,
}

impl Tool {
    pub const ALL: [(Tool, &'static str, &'static str); 11] = [
        (Tool::Select, "選択", "V"),
        (Tool::Line, "直線", "L"),
        (Tool::Rect, "矩形", "R"),
        (Tool::Circle, "円", "C"),
        (Tool::Ellipse, "楕円", "E"),
        (Tool::Polygon, "多角形", "G"),
        (Tool::Star, "星", "S"),
        (Tool::Polyline, "折れ線", "P"),
        (Tool::Arc3, "円弧 3 点", "A"),
        (Tool::Curve, "曲線", "B"),
        (Tool::Pen, "ペン", "N"),
    ];
    /// クリックで点を置いていくツールか。
    pub fn is_click_tool(self) -> bool {
        matches!(self, Tool::Polyline | Tool::Arc3 | Tool::Curve)
    }
    fn kind(self) -> Option<&'static str> {
        match self {
            Tool::Select | Tool::Polyline | Tool::Arc3 | Tool::Curve | Tool::Pen => None,
            Tool::Line => Some("line"),
            Tool::Rect => Some("rect"),
            Tool::Circle => Some("circle"),
            Tool::Ellipse => Some("ellipse"),
            Tool::Polygon => Some("polygon"),
            Tool::Star => Some("star"),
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
    /// ペンツールで置いた節点（位置・入る側・出る側の取っ手）。
    pub pen: Vec<(P, Option<P>, Option<P>)>,
    /// 選んでいるパスの節点（図形, 部分パス, 節点）。インスペクタの節点の操作と Delete に使う。
    pub node_sel: Option<(usize, usize, usize)>,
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
            pen: Vec::new(),
            node_sel: None,
            texture: None,
            tex_key: None,
        }
    }
}

impl CanvasState {
    /// 作図の途中（折れ線・3 点円弧・曲線の点、ペンの節点）を取り消す。
    pub fn cancel_drawing(&mut self) {
        self.clicks.clear();
        self.pen.clear();
    }

    pub fn reset_view(&mut self) {
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }
}

const ACCENT: Color32 = Color32::from_rgb(56, 189, 248);
const EXPR: Color32 = Color32::from_rgb(251, 146, 60);
const PAD_GUIDE: Color32 = Color32::from_rgb(236, 72, 153);
const KEYLINE: Color32 = Color32::from_rgb(99, 102, 241);

/// アイコンの基準枠（ワールド座標）。余白の内側（描ける範囲）の短い辺 `l` を基準に、
/// キャンバスの真ん中へ置く。円は直径 `l`、正方形は一辺 0.9 `l`、縦長は 0.8 `l` × `l`、横長は `l` × 0.8 `l`
/// （24 グリッド・余白 2 なら円 20、正方形 18、縦長 16×20、横長 20×16）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keylines {
    pub center: P,
    pub radius: f64,
    /// それぞれ（左上, 右下）
    pub square: (P, P),
    pub portrait: (P, P),
    pub landscape: (P, P),
}

pub fn keylines(width: f64, height: f64, padding: f64) -> Keylines {
    let pad = if padding > 0.0 && padding * 2.0 < width.min(height) { padding } else { 0.0 };
    let l = (width - pad * 2.0).min(height - pad * 2.0);
    let c = p(width / 2.0, height / 2.0);
    let rect = |w: f64, h: f64| (p(c.x - w / 2.0, c.y - h / 2.0), p(c.x + w / 2.0, c.y + h / 2.0));
    Keylines {
        center: c,
        radius: l / 2.0,
        square: rect(l * 0.9, l * 0.9),
        portrait: rect(l * 0.8, l),
        landscape: rect(l, l * 0.8),
    }
}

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

    // キーライン（グリッドと同じく、アイコンの下に薄く敷く）
    if app.settings.show_keylines {
        let k = keylines(w as f64, h as f64, app.ev.padding);
        let col = KEYLINE.gamma_multiply(if dark { 0.75 } else { 0.55 });
        let st = Stroke::new(1.0, col);
        let scr = |(a, b): (P, P)| Rect::from_min_max(view.to_screen(a), view.to_screen(b));
        painter.circle_stroke(view.to_screen(k.center), k.radius as f32 * view.scale, st);
        for r in [k.square, k.portrait, k.landscape] {
            painter.rect_stroke(scr(r), 0.0, st, StrokeKind::Middle);
        }
        // 対角線と中心の十字
        let (tl, br) = (view.to_screen(p(0.0, 0.0)), view.to_screen(p(w as f64, h as f64)));
        let thin = Stroke::new(1.0, col.gamma_multiply(0.6));
        painter.line_segment([tl, br], thin);
        painter.line_segment([pos2(br.x, tl.y), pos2(tl.x, br.y)], thin);
        let cs = view.to_screen(k.center);
        painter.line_segment([pos2(tl.x, cs.y), pos2(br.x, cs.y)], thin);
        painter.line_segment([pos2(cs.x, tl.y), pos2(cs.x, br.y)], thin);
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
    let selection = app.selection();
    for item in &app.ev.scene {
        let is_sel = selection.contains(&item.entity);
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
    let hs = app.selected.map(|s| handles(&app.recipe, &app.ev, s)).unwrap_or_default();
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
    // パスの取っ手（in0, out0, …）は、節点（p0, …）との間に細い線を引き、丸で描く
    for h in &hs {
        if let Some(k) = h.name.strip_prefix("in").or_else(|| h.name.strip_prefix("out"))
            && let Some(node) = hs.iter().find(|n| n.name == format!("p{k}"))
        {
            painter.line_segment([view.to_screen(node.pos), view.to_screen(h.pos)], Stroke::new(1.0, ACCENT.gamma_multiply(0.7)));
        }
    }
    for h in &hs {
        let c = view.to_screen(h.pos);
        if let HandleKind::Node { s, n } = h.kind
            && app.canvas.node_sel == Some((h.entity, s, n))
        {
            painter.circle_stroke(c, 8.0, Stroke::new(2.0, ACCENT));
        }
        if h.name.starts_with("in") || h.name.starts_with("out") {
            let hot = hovered_handle.as_ref().is_some_and(|hh| hh.name == h.name);
            let fill = if h.fully_locked() { Color32::from_gray(90) } else { Color32::WHITE };
            painter.circle_filled(c, if hot { 5.0 } else { 3.5 }, fill);
            painter.circle_stroke(c, if hot { 5.0 } else { 3.5 }, Stroke::new(1.5, if h.locked.is_empty() { ACCENT } else { EXPR }));
            continue;
        }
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
        if h.locked.len() < h.keys.len() && h.keys.len() == 2 {
            tip.push_str("\nCtrl+ドラッグで縦・横・45° だけに動かす");
        }
        // 明るいキャンバスの上でも、図形の上でも読めるように、下地を敷く
        let text = painter.layout_no_wrap(tip, egui::FontId::proportional(12.0), Color32::from_rgb(226, 232, 240));
        let pad = vec2(6.0, 4.0);
        let size = text.size() + pad * 2.0;
        let at = view.to_screen(h.pos) + vec2(10.0, -10.0 - size.y);
        // 端の点でも切れないように、キャンバスの欄の中へ寄せる
        let at = pos2(at.x.min(rect.max.x - size.x).max(rect.min.x), at.y.max(rect.min.y));
        painter.rect_filled(Rect::from_min_size(at, size), 4.0, Color32::from_rgba_unmultiplied(24, 27, 34, 235));
        painter.galley(at + pad, text, Color32::WHITE);
    }

    draw_in_progress(app, ui, rect, &painter, &view, tol);

    handle_mouse(app, ui, &response, &view, &painter, Mouse { panning, space, primary_down, rect, hover, hovered_handle: &hovered_handle });
}

mod input;
mod preview;
#[cfg(test)]
mod tests;
mod tools;

use input::{Mouse, handle_mouse};
use preview::draw_in_progress;
pub use tools::{finish_click_tool, finish_pen};
use tools::*;
