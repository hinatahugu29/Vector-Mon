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
            "ellipse" => Geom::Ellipse { c: *a, rx: (b.x - a.x).abs(), ry: (b.y - a.y).abs() },
            "polygon" => Geom::Polyline { pts: vmon_core::geom::polygon_points(*a, a.dist(*b), POLYGON_SIDES, (b.y - a.y).atan2(b.x - a.x).to_degrees(), None), closed: true },
            "star" => {
                let r = a.dist(*b);
                let pts = vmon_core::geom::polygon_points(*a, r, STAR_SIDES, (b.y - a.y).atan2(b.x - a.x).to_degrees(), Some(r * STAR_INNER));
                Geom::Polyline { pts, closed: true }
            }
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
            format!(
                "{} , {}{}",
                vmon_core::recipe::fmt_num(b.x),
                vmon_core::recipe::fmt_num(b.y),
                match *kind {
                    "line" => "（Ctrl で縦横・45°）",
                    "rect" => "（Ctrl で正方形）",
                    "circle" => "（Ctrl で半径をグリッドの刻みに）",
                    "ellipse" => "（Ctrl で円に）",
                    "polygon" => "（Ctrl で頂点を縦横・45° に）",
                    "star" => "（Ctrl で頂点を縦横・45° に。内側の半径はあとで点で動かせます）",
                    _ => "",
                }
            ),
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
            let targets = if !alt0 && app.settings.object_snap { snap_scene(&app.recipe, &app.ev, None, app.settings.show_construction, app.settings.curve_snap) } else { SnapScene::default() };
            // Ctrl: 縦・横・45° に固定（折れ線は前の点から、3 点円弧は始点から）
            let from = if ui.input(|i| i.modifiers.command) { lock_origin(app.canvas.tool, &app.canvas.clicks) } else { None };
            let (q, hit) = place_point(w, snap0, &targets, SNAP_PX / view.scale as f64, from);
            if let Some(o) = from {
                draw_guide(&painter, &view, rect, o, lock_angle(o, q, None).1);
            }
            if let Some(t) = &hit {
                draw_snap(&painter, &view, t);
            }
            pts.push(q);
        }
        let g = match (app.canvas.tool, pts.len()) {
            (Tool::Arc3, 3) => vmon_core::geom::arc_through(pts[0], pts[1], pts[2]).map(|(c, r, start, end)| Geom::Arc { c, r, start, end }),
            (Tool::Curve, _) => {
                // 最初の点に重ねたら閉じた曲線
                let closed = pts.len() >= 4 && pts[0].dist(*pts.last().unwrap()) < 1e-9;
                vmon_core::geom::smooth_geom(if closed { &pts[..pts.len() - 1] } else { &pts }, closed)
            }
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
            Tool::Arc3 => ["始点", "通過点（Ctrl で始点から縦横・45°）", "終点（Ctrl で弦を縦横・45°）"].get(app.canvas.clicks.len()).copied().unwrap_or(""),
            _ => "ダブルクリック・Enter で確定 / 最初の点で閉じる / Esc で取り消し / Ctrl で縦横・45° に固定",
        };
        if let Some(w) = app.canvas.hover_world {
            painter.text(view.to_screen(w) + vec2(12.0, 12.0), egui::Align2::LEFT_TOP, hint, egui::FontId::proportional(12.0), ACCENT);
        }
    }
    // ペンで置いた節点（と、最後の節点からカーソルまで）
    if app.canvas.tool == Tool::Pen && !app.canvas.pen.is_empty() {
        let mut nodes = app.canvas.pen.clone();
        if !matches!(app.canvas.drag, Some(Drag::Pen { .. }))
            && let Some(w) = app.canvas.hover_world
        {
            nodes.push((w, None, None));
        }
        let mut segs = Vec::new();
        vmon_core::geom::bezier_segs(&nodes, false, &mut segs);
        let g = Geom::Path { start: nodes[0].0, segs, closed: false, base: Box::new(Geom::Polyline { pts: vec![nodes[0].0], closed: false }) };
        for (q, _) in g.flatten(tol) {
            painter.add(Shape::line(q.iter().map(|q| view.to_screen(*q)).collect(), Stroke::new(1.5, ACCENT)));
        }
        for (q, hi, ho) in &app.canvas.pen {
            for h in [hi, ho].into_iter().flatten() {
                painter.line_segment([view.to_screen(*q), view.to_screen(*h)], Stroke::new(1.0, ACCENT.gamma_multiply(0.7)));
                painter.circle_filled(view.to_screen(*h), 3.0, Color32::WHITE);
            }
            painter.rect_filled(Rect::from_center_size(view.to_screen(*q), Vec2::splat(7.0)), 1.0, ACCENT);
        }
        if let Some(w) = app.canvas.hover_world {
            let hint = if app.canvas.pen.len() >= 2 && view.to_screen(app.canvas.pen[0].0).distance(view.to_screen(w)) <= 8.0 {
                "押すと閉じて確定"
            } else {
                "クリックで角 / 押してドラッグで曲線 / ダブルクリック・Enter で確定 / 最初の節点で閉じる / Esc で取り消し"
            };
            painter.text(view.to_screen(w) + vec2(12.0, 12.0), egui::Align2::LEFT_TOP, hint, egui::FontId::proportional(12.0), ACCENT);
        }
    }
    // 範囲選択の枠
    if let Some(Drag::Marquee { a, b, .. }) = &app.canvas.drag {
        let r = Rect::from_two_pos(view.to_screen(*a), view.to_screen(*b));
        painter.rect_filled(r, 0.0, ACCENT.gamma_multiply(0.08));
        painter.rect_stroke(r, 0.0, Stroke::new(1.0, ACCENT), StrokeKind::Inside);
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
    // 点への吸着（Alt で切れる）。作図ではすべての図形の点、ドラッグでは動かしている図形を除いた点
    let osnap = !alt && app.settings.object_snap;
    let show_c = app.settings.show_construction;
    let stol = SNAP_PX / view.scale as f64;
    let curves = app.settings.curve_snap;
    let draw_targets = if osnap && app.canvas.tool != Tool::Select { snap_scene(&app.recipe, &app.ev, None, show_c, curves) } else { SnapScene::default() };
    // 作図ツールで、まだ押していないときも吸着先を示す
    if app.canvas.drag.is_none()
        && !(app.canvas.tool.is_click_tool() && !app.canvas.clicks.is_empty())
        && let Some(w) = app.canvas.hover_world
        && let Some(t) = draw_targets.find(w, stol)
    {
        draw_snap(&painter, &view, &t);
    }
    let pressed = ui.input(|i| i.pointer.primary_pressed());
    if pressed && response.hovered() && let Some(hp) = hover {
        app.canvas.param_mode = false;
        let world = view.to_world(hp);
        let ctrl = ui.input(|i| i.modifiers.command);
        // 節点の選択は、節点（か取っ手）を押したときだけ残す
        app.canvas.node_sel = None;
        if app.canvas.tool == Tool::Pen {
            let from = if ctrl { app.canvas.pen.last().map(|n| n.0) } else { None };
            let q = place_point(world, snap, &draw_targets, stol, from).0;
            let near_first = app.canvas.pen.len() >= 2 && view.to_screen(app.canvas.pen[0].0).distance(hp) <= 8.0;
            if near_first {
                finish_pen(app, true);
            } else if !app.canvas.pen.last().is_some_and(|l| l.0.dist(q) < 1e-9) {
                // （ダブルクリックの 2 回目は同じ点なので足さない）
                app.canvas.pen.push((q, None, None));
                app.canvas.drag = Some(Drag::Pen { idx: app.canvas.pen.len() - 1, press: hp });
            }
        } else if app.canvas.tool.is_click_tool() {
            let from = if ctrl { lock_origin(app.canvas.tool, &app.canvas.clicks) } else { None };
            let q = place_point(world, snap, &draw_targets, stol, from).0;
            // ダブルクリックの 2 回目は同じ点なので足さない（確定は下の double_clicked で）
            if !app.canvas.clicks.last().is_some_and(|l| l.dist(q) < 1e-9) {
                app.canvas.clicks.push(q);
            }
            if app.canvas.tool == Tool::Arc3 && app.canvas.clicks.len() >= 3 {
                finish_click_tool(app);
            }
        } else if ctrl
            && app.canvas.tool == Tool::Select
            && app.selected.is_some()
            && !hovered_handle.as_ref().is_some_and(|h| Some(h.entity) == app.selected)
            && hit_test(&app.ev, world, 6.0 / view.scale as f64, app.settings.show_construction) != app.selected
        {
            // （選んでいる図形の点・本体を Ctrl で押したときは、下の軸固定のドラッグにする）
            // Ctrl+クリック: 2 つ目の図形（関係を付ける相手）
            let tol = 6.0 / view.scale as f64;
            let hit = hit_test(&app.ev, world, tol, app.settings.show_construction);
            app.selected2 = hit.filter(|h| Some(*h) != app.selected);
        } else if let Some(kind) = app.canvas.tool.kind() {
            let a = place_point(world, snap, &draw_targets, stol, None).0;
            app.canvas.drag = Some(Drag::Create { kind, a, b: a });
        } else if let Some(h) = hovered_handle.clone() {
            if let HandleKind::Node { s, n } | HandleKind::Ctrl { s, n, .. } = h.kind {
                app.canvas.node_sel = Some((h.entity, s, n));
            }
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
            let shift_key = ui.input(|i| i.modifiers.shift);
            let sel = app.selection();
            if let Some(entity) = hit {
                // Shift: 動かさずに離したら選択に足す・外す（動かしたら式のパラメータ調整）
                // まとめて選んでいる図形を押したら、まとめて動かす
                let group = if !shift_key && sel.len() > 1 && sel.contains(&entity) {
                    sel.iter().copied().filter(|&j| j != entity).collect()
                } else {
                    if !shift_key {
                        app.selected = Some(entity);
                    }
                    Vec::new()
                };
                if !shift_key {
                    app.selected2 = None;
                }
                app.canvas.drag = Some(Drag::Body {
                    entity,
                    start_world: world,
                    start: app.recipe.clone(),
                    start_ev: app.ev.clone(),
                    press: hp,
                    moved: false,
                    last: DragResult::default(),
                    group,
                    toggle: shift_key,
                });
            } else {
                if !shift_key {
                    app.selected = None;
                    app.selected2 = None;
                }
                app.canvas.drag = Some(Drag::Marquee { a: world, b: world, add: shift_key });
            }
        }
    }

    if matches!(app.canvas.tool, Tool::Polyline | Tool::Curve) && response.double_clicked() && app.canvas.clicks.len() >= 2 {
        finish_click_tool(app);
    }
    if app.canvas.tool == Tool::Pen && response.double_clicked() && app.canvas.pen.len() >= 2 {
        finish_pen(app, false);
    }

    if primary_down {
        app.canvas.param_mode |= app.canvas.param_lock || ui.input(|i| i.modifiers.shift);
        let shift = app.canvas.param_mode;
        // Ctrl: 動きを縦・横・45° の斜めのいちばん近い向きに固定する（その向きの補助線を出す）
        let lock = ui.input(|i| i.modifiers.command);
        let mut guide: Option<(P, P)> = None;
        let mut snapped: Option<SnapTarget> = None;
        if let (Some(drag), Some(pos)) = (app.canvas.drag.as_mut(), ui.input(|i| i.pointer.interact_pos())) {
            let world = view.to_world(pos);
            let mut param_msg: Option<(bool, String)> = None;
            // Shift: 代表点の式が依存しているパラメータを動かす（式は残す）
            let mut by_params = |r: &mut Recipe, start: &Recipe, entity: usize, name: &str, to: P, last: &mut DragResult| {
                *last = DragResult::default();
                match drag_params(r, start, entity, name, to) {
                    Ok(ch) => {
                        // 範囲（min・max）の端で止まったパラメータには印を付ける
                        let mut at_edge = false;
                        let s: Vec<String> = ch
                            .iter()
                            .map(|(n, v)| {
                                let edge = r.parameters.get(n).and_then(|p| {
                                    if p.max == Some(*v) {
                                        Some("（上限）")
                                    } else if p.min == Some(*v) {
                                        Some("（下限）")
                                    } else {
                                        None
                                    }
                                });
                                at_edge |= edge.is_some();
                                format!("${n}={}{}", vmon_core::recipe::fmt_num(*v), edge.unwrap_or(""))
                            })
                            .collect();
                        let tail = if at_edge { " — 範囲の端です。パラメータの値の欄に入力すると範囲を広げられます" } else { "" };
                        param_msg = Some((true, if s.is_empty() { "パラメータ調整: 変化なし".into() } else { format!("パラメータ調整: {}{tail}", s.join(", ")) }));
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
                        let world = if lock {
                            let pw = view.to_world(*press);
                            let (lw, dir) = lock_angle(pw, world, None);
                            guide = Some((handle.pos, dir));
                            p(handle.pos.x + lw.x - pw.x, handle.pos.y + lw.y - pw.y)
                        } else {
                            world
                        };
                        // ほかの図形の点へ吸着（固定中は、吸着先を固定した線に下ろした点）
                        let mut step = snap;
                        let mut world = world;
                        if osnap {
                            let targets = snap_scene(start, start_ev, Some(handle.entity), show_c, curves);
                            // 固定中は線の上への吸着は使わない（固定した線に下ろすと線から外れるため）
                            if let Some(t) = targets.find(world, stol).filter(|t| guide.is_none() || t.kind != SnapKind::OnCurve) {
                                world = match guide {
                                    Some((o, dir)) => onto_line(o, dir, t.pos),
                                    None => t.pos,
                                };
                                step = None;
                                snapped = Some(t);
                            }
                        }
                        // Alt: なめらかな節点の取っ手を、反対側と切り離して片方だけ動かす
                        let mut h = handle.clone();
                        if alt && let HandleKind::Ctrl { mirror, .. } = &mut h.kind {
                            *mirror = false;
                        }
                        if shift {
                            by_params(&mut r, start, handle.entity, &handle.name, world, last);
                        } else {
                            *last = drag_handle(&mut r, start_ev, &h, world, step);
                        }
                        Some(r)
                    }
                }
                Drag::Create { kind, a, b } => {
                    // Ctrl の固定をする作図では、線の上への吸着は使わない
                    let fixes = lock && matches!(*kind, "line" | "polygon" | "star");
                    let (q, hit) = place_point(world, snap, &draw_targets, stol, if fixes { Some(*a) } else { None });
                    *b = q;
                    snapped = hit;
                    if lock {
                        match *kind {
                            // 直線・多角形の頂点は縦・横・45°、矩形・楕円は正方形・円
                            "line" | "polygon" | "star" => {
                                let (q, dir) = lock_angle(*a, *b, if snapped.is_some() { None } else { snap });
                                *b = q;
                                guide = Some((*a, dir));
                            }
                            "rect" | "ellipse" => *b = square_corner(*a, *b),
                            // 円は半径をグリッドの刻みに（吸着より優先）
                            "circle" => {
                                let step = if app.settings.snap > 0.0 { app.settings.snap } else { 1.0 };
                                let q = round_radius(*a, *b, step);
                                if q.dist(*b) > 1e-9 {
                                    snapped = None;
                                }
                                *b = q;
                            }
                            _ => {}
                        }
                    }
                    None
                }
                Drag::Marquee { b, .. } => {
                    *b = world;
                    None
                }
                Drag::Pen { idx, press } => {
                    // 押した位置から離れたら取っ手を引き出す（反対側は点対称）
                    if press.distance(pos) > 3.0
                        && let Some(n) = app.canvas.pen.get_mut(*idx)
                    {
                        let q = p(snap_v(world.x, snap), snap_v(world.y, snap));
                        n.2 = Some(q);
                        n.1 = Some(n.0.add(n.0.sub(q)));
                    }
                    None
                }
                Drag::Body { entity, start_world, start, start_ev, press, moved, last, group, .. } => {
                    *moved |= press.distance(pos) > 2.0;
                    if !*moved {
                        None
                    } else {
                        let mut r = start.clone();
                        let world = if lock {
                            let (lw, dir) = lock_angle(*start_world, world, None);
                            guide = Some((*start_world, dir));
                            lw
                        } else {
                            world
                        };
                        let mut d = p(world.x - start_world.x, world.y - start_world.y);
                        let mut step = snap;
                        if osnap && let Some(Ok(ee)) = start_ev.entities.get(*entity) {
                            // 図形の点（端・角・中心）のどれかが、ほかの図形の点に乗るよう動きを直す
                            let pts: Vec<P> = vmon_core::edit::entity_points(start, start_ev, *entity, &ee.geom).into_iter().map(|(_, q)| q).collect();
                            let mut pts = pts;
                            for &j in group.iter() {
                                if let Some(Ok(ej)) = start_ev.entities.get(j) {
                                    pts.extend(vmon_core::edit::entity_points(start, start_ev, j, &ej.geom).into_iter().map(|(_, q)| q));
                                }
                            }
                            let mut except = group.clone();
                            except.push(*entity);
                            let targets = snap_targets_except(start, start_ev, &except, show_c);
                            let (nd, hit) = vmon_core::edit::snap_offset(&pts, d, &targets, stol);
                            if hit.is_some() {
                                d = match guide {
                                    Some((_, dir)) => onto_line(p(0.0, 0.0), dir, nd),
                                    None => nd,
                                };
                                step = None;
                                snapped = hit;
                            }
                        }
                        if shift {
                            if let Some(h0) = handles(start, start_ev, *entity).into_iter().next() {
                                let to = p(h0.pos.x + d.x, h0.pos.y + d.y);
                                by_params(&mut r, start, *entity, &h0.name, to, last);
                            }
                        } else if group.is_empty() {
                            *last = move_entity(&mut r, start_ev, *entity, d, step);
                        } else {
                            // まとめて動かす: 押した図形のスナップした動きを、ほかの図形にもそのまま使う
                            let dd = vmon_core::edit::snapped_delta(start, start_ev, *entity, d, step);
                            *last = move_entity(&mut r, start_ev, *entity, dd, None);
                            for &j in group.iter() {
                                let one = move_entity(&mut r, start_ev, j, dd, None);
                                // ほかの図形の項目は「id:項目」で持つ（知らせで図形ごとに分けるため）
                                let jid = start.entities.get(j).map(|e| e.id.as_str()).unwrap_or("?");
                                last.blocked.extend(one.blocked.into_iter().map(|k| format!("{jid}:{k}")));
                            }
                        }
                        Some(r)
                    }
                }
            };
            if let Some(r) = new_recipe {
                app.edit(Some("canvas-drag"), |cur| *cur = r);
            }
            if let Some((o, dir)) = guide {
                draw_guide(&painter, &view, rect, o, dir);
            }
            if let Some(t) = &snapped {
                draw_snap(&painter, &view, t);
            }
            if let Some((ok, m)) = param_msg {
                app.set_status(ok, m);
            }
        }
    } else if let Some(drag) = app.canvas.drag.take() {
        let (entity, last, moved) = match drag {
            Drag::Handle { handle, last, moved, .. } => (handle.entity, last, moved),
            Drag::Marquee { a, b, add } => {
                // 小さすぎる（クリックだけ）なら、押したときに選択を外したまま
                if view.to_screen(a).distance(view.to_screen(b)) > 3.0 {
                    let found = entities_in_rect(&app.ev, a, b, app.settings.show_construction);
                    let mut v = if add { app.selection() } else { Vec::new() };
                    for i in found {
                        if !v.contains(&i) {
                            v.push(i);
                        }
                    }
                    let primary = app.selected;
                    app.set_selection(&v, primary);
                    if v.len() > 1 {
                        app.set_status(true, format!("{} 個の図形を選びました（ドラッグでまとめて移動、Delete で削除、Ctrl+D で複製、Ctrl+C でコピー）", v.len()));
                    }
                }
                return;
            }
            Drag::Body { entity, last, moved, group, toggle, .. } => {
                if !moved {
                    if toggle {
                        app.toggle_selected(entity);
                    } else if !group.is_empty() {
                        // まとめて選んでいる中の 1 つをクリックだけしたら、それだけを選ぶ
                        app.set_selection(&[entity], None);
                    }
                } else if toggle && !app.selection().contains(&entity) {
                    app.selected = Some(entity);
                }
                (entity, last, moved)
            }
            Drag::Pen { .. } => return,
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
            // 図形ごとに分ける（まとめて動かしたほかの図形の項目は「id:項目」）
            let mut by_id: Vec<(String, Vec<String>)> = Vec::new();
            for b in &last.blocked {
                let (eid, key) = match b.split_once(':') {
                    Some((e, k)) => (e.to_string(), k.to_string()),
                    None => (id.clone(), b.clone()),
                };
                match by_id.iter_mut().find(|(e, _)| *e == eid) {
                    Some((_, keys)) => {
                        if !keys.contains(&key) {
                            keys.push(key);
                        }
                    }
                    None => by_id.push((eid, vec![key])),
                }
            }
            let blocked_msg = (!by_id.is_empty()).then(|| {
                let parts: Vec<String> = by_id.iter().map(|(e, keys)| format!("「{e}」の {}", keys.join(", "))).collect();
                format!("{} は式で決まっているため動かしていません（インスペクタの「数値に固定」で外せます）", parts.join(" / "))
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

/// クリックで点を置くツールで、Ctrl の固定の元になる点（折れ線は前の点、3 点円弧は始点: 弦が縦・横・45° になる）。
fn lock_origin(tool: Tool, clicks: &[P]) -> Option<P> {
    match tool {
        Tool::Arc3 => clicks.first().copied(),
        _ => clicks.last().copied(),
    }
}

/// 固定した向きの補助線（`o` を通る、キャンバスいっぱいの破線）。
fn draw_guide(painter: &egui::Painter, view: &View, rect: Rect, o: P, dir: P) {
    let s = view.to_screen(o);
    let v = vec2(dir.x as f32, dir.y as f32) * (rect.width() + rect.height());
    painter.with_clip_rect(rect).extend(Shape::dashed_line(&[s - v, s + v], Stroke::new(1.0, ACCENT), 6.0, 4.0));
}

/// `q` を、`o` を通り向き `dir`（単位ベクトル）の線に下ろした点。
fn onto_line(o: P, dir: P, q: P) -> P {
    let t = (q.x - o.x) * dir.x + (q.y - o.y) * dir.y;
    p(o.x + dir.x * t, o.y + dir.y * t)
}

/// 点への吸着の届く範囲（画面のピクセル）。
const SNAP_PX: f64 = 8.0;
/// 多角形ツールで作る辺の数（図形の既定と同じ。あとからインスペクタで変える）。
const POLYGON_SIDES: usize = 6;

/// 作図の点: 吸着先が近ければそこ、なければグリッド。`lock_from` があれば、その点から縦・横・45° に固定する
/// （吸着先は固定した線に下ろした点になる）。
/// 範囲（a, b の矩形）にすっかり入る図形（複製や、表示していない補助線は除く）。
fn entities_in_rect(ev: &Evaluation, a: P, b: P, show_construction: bool) -> Vec<usize> {
    let (x0, x1, y0, y1) = (a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y));
    let mut inside: Vec<(usize, bool)> = Vec::new();
    for item in ev.scene.iter().filter(|s| !s.copy && (!s.construction || show_construction)) {
        let ok = item.geom.flatten(0.05).iter().flat_map(|(pts, _)| pts.iter()).all(|q| {
            let q = item.transform.apply(*q);
            (x0..=x1).contains(&q.x) && (y0..=y1).contains(&q.y)
        });
        match inside.iter_mut().find(|(e, _)| *e == item.entity) {
            Some(slot) => slot.1 &= ok,
            None => inside.push((item.entity, ok)),
        }
    }
    let mut v: Vec<usize> = inside.into_iter().filter(|(_, ok)| *ok).map(|(e, _)| e).collect();
    v.sort_unstable();
    v
}

/// `lock_from` があるとき（Ctrl の固定中）は、線の上への吸着は使わない（固定した線に下ろすと線から外れるため）。
fn place_point(world: P, grid: Option<f64>, targets: &SnapScene, tol: f64, lock_from: Option<P>) -> (P, Option<SnapTarget>) {
    let hit = targets.find(world, tol).filter(|t| lock_from.is_none() || t.kind != SnapKind::OnCurve);
    let mut q = match &hit {
        Some(t) => t.pos,
        None => p(snap_v(world.x, grid), snap_v(world.y, grid)),
    };
    if let Some(l) = lock_from {
        q = lock_angle(l, q, if hit.is_some() { None } else { grid }).0;
    }
    (q, hit)
}

/// 吸着した点の印（輪と、どの点か）。
/// 点は輪、交点は ×、線の上は ◇。
fn draw_snap(painter: &egui::Painter, view: &View, t: &SnapTarget) {
    let s = view.to_screen(t.pos);
    let st = Stroke::new(2.0, SNAP_COLOR);
    match t.kind {
        SnapKind::Point => {
            painter.circle_stroke(s, 7.0, st);
        }
        SnapKind::Intersection => {
            painter.line_segment([s + vec2(-6.0, -6.0), s + vec2(6.0, 6.0)], st);
            painter.line_segment([s + vec2(-6.0, 6.0), s + vec2(6.0, -6.0)], st);
        }
        SnapKind::OnCurve => {
            let d = [vec2(0.0, -7.0), vec2(7.0, 0.0), vec2(0.0, 7.0), vec2(-7.0, 0.0)];
            painter.add(Shape::closed_line(d.iter().map(|v| s + *v).collect(), st));
        }
    }
    painter.text(s + vec2(10.0, 8.0), egui::Align2::LEFT_TOP, &t.label, egui::FontId::monospace(11.0), SNAP_COLOR);
}

const SNAP_COLOR: Color32 = Color32::from_rgb(52, 211, 153);

fn snap_v(v: f64, step: Option<f64>) -> f64 {
    snap(v, step)
}

/// ペンで置いた節点からパスを作る（`closed` なら閉じる）。
pub fn finish_pen(app: &mut VectorMonApp, closed: bool) {
    let mut nodes = std::mem::take(&mut app.canvas.pen);
    nodes.dedup_by(|b, a| {
        // 同じ位置に続けて置いた節点（ダブルクリックの 2 回目など）は 1 つに（取っ手は先のものを残す）
        let same = a.0.dist(b.0) < 1e-9;
        if same && a.2.is_none() {
            a.2 = b.2;
        }
        same
    });
    app.canvas.drag = None;
    if nodes.len() < 2 {
        app.set_status(false, "ペンは節点を 2 つ以上置いてください（ダブルクリック・Enter で確定）");
        return;
    }
    let id = app.recipe.fresh_id("path");
    let e = vmon_core::edit::pen_path_entity(id.clone(), &nodes, closed);
    app.edit(None, |r| r.entities.push(e));
    app.selected2 = None;
    app.selected = Some(app.recipe.entities.len() - 1);
    app.canvas.tool = Tool::Select;
    app.set_status(true, format!("パス「{id}」を追加しました（節点 {}{}）", nodes.len(), if closed { "・閉じた形" } else { "" }));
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
        Tool::Curve => {
            let mut pts = pts;
            pts.dedup_by(|a, b| a.dist(*b) < 1e-9);
            if pts.len() < 2 {
                app.set_status(false, "曲線は 2 点以上置いてください（ダブルクリック・Enter で確定）");
                return;
            }
            let closed = pts.len() >= 4 && pts[0].dist(*pts.last().unwrap()) < 1e-9;
            if closed {
                pts.pop();
            }
            let id = app.recipe.fresh_id("path");
            vmon_core::edit::smooth_path_entity(id, &pts, closed)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Settings;

    fn app_with(entities: &str) -> VectorMonApp {
        let r = Recipe::from_json_str(&format!(
            r#"{{ "format": "vector-mon/recipe", "version": 1, "canvas": {{ "width": 24, "height": 24 }}, "entities": [{entities}] }}"#
        ))
        .unwrap();
        VectorMonApp::with_state(Settings::default(), r)
    }

    /// キャンバスで a → b（ワールド座標）へドラッグする。`ctrl` は動かしている間ずっと押す。
    /// 実機の操作ツールでは修飾キーが届かないので、egui への入力を直接作って確かめる。
    fn drag(app: &mut VectorMonApp, a: P, b: P, ctrl: bool) {
        drag_with(app, a, b, egui::Modifiers { ctrl, command: ctrl, ..Default::default() });
    }

    fn drag_with(app: &mut VectorMonApp, a: P, b: P, mods: egui::Modifiers) {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let mut area = Rect::NOTHING;
        let (w, h) = (app.ev.width as f32, app.ev.height as f32);
        let to_screen = move |q: P, area: Rect| {
            let scale = (area.width() / w).min(area.height() / h) * 0.88;
            let origin = area.center() - vec2(w, h) * scale / 2.0;
            pos2(origin.x + q.x as f32 * scale, origin.y + q.y as f32 * scale)
        };
        let mut sa = Pos2::ZERO;
        let mut sb = Pos2::ZERO;
        for frame in 0..7 {
            let mut input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let ev = &mut input.events;
            match frame {
                1 => ev.push(egui::Event::PointerMoved(sa)),
                2 => ev.push(egui::Event::PointerButton { pos: sa, button: PointerButton::Primary, pressed: true, modifiers: mods }),
                3 | 4 => {
                    ev.push(egui::Event::ModifiersChanged(mods));
                    let t = if frame == 3 { 0.5 } else { 1.0 };
                    ev.push(egui::Event::PointerMoved(sa + (sb - sa) * t));
                }
                5 => ev.push(egui::Event::PointerButton { pos: sb, button: PointerButton::Primary, pressed: false, modifiers: mods }),
                _ => {}
            }
            if frame >= 1 {
                input.events.insert(0, egui::Event::ModifiersChanged(mods));
            }
            let mut out = ctx.run_ui(input, |ui| {
                area = ui.available_rect_before_wrap();
                show_canvas(app, ui);
            });
            out.textures_delta.clear();
            if frame == 0 {
                sa = to_screen(a, area);
                sb = to_screen(b, area);
            }
        }
    }

    /// 速いクリック: 押すと離すが同じ一コマに入る（`moved_first` なら、その前のコマでカーソルを動かしておく）。
    fn quick_click(app: &mut VectorMonApp, a: P, moved_first: bool) {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let mut area = Rect::NOTHING;
        let (w, h) = (app.ev.width as f32, app.ev.height as f32);
        let mut sa = Pos2::ZERO;
        for frame in 0..5 {
            let mut input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let ev = &mut input.events;
            match frame {
                1 if moved_first => ev.push(egui::Event::PointerMoved(sa)),
                2 => {
                    if !moved_first {
                        ev.push(egui::Event::PointerMoved(sa));
                    }
                    ev.push(egui::Event::PointerButton { pos: sa, button: PointerButton::Primary, pressed: true, modifiers: Default::default() });
                    ev.push(egui::Event::PointerButton { pos: sa, button: PointerButton::Primary, pressed: false, modifiers: Default::default() });
                }
                _ => {}
            }
            let mut out = ctx.run_ui(input, |ui| {
                area = ui.available_rect_before_wrap();
                show_canvas(app, ui);
            });
            out.textures_delta.clear();
            if frame == 0 {
                let scale = (area.width() / w).min(area.height() / h) * 0.88;
                let origin = area.center() - vec2(w, h) * scale / 2.0;
                sa = pos2(origin.x + a.x as f32 * scale, origin.y + a.y as f32 * scale);
            }
        }
    }

    #[test]
    fn pen_tool_clicks_corners_drags_curves_and_closes() {
        let mut app = app_with("");
        app.canvas.tool = Tool::Pen;
        drag(&mut app, p(4.0, 18.0), p(4.0, 18.0), false); // 角
        drag(&mut app, p(12.0, 6.0), p(16.0, 6.0), false); // 押してドラッグ: 取っ手
        assert_eq!(app.canvas.pen[1], (p(12.0, 6.0), Some(p(8.0, 6.0)), Some(p(16.0, 6.0))));
        drag(&mut app, p(20.0, 18.0), p(20.0, 18.0), false);
        assert_eq!(app.canvas.pen.len(), 3);
        drag(&mut app, p(4.0, 18.0), p(4.0, 18.0), false); // 最初の節点を押すと閉じて確定
        assert!(app.canvas.pen.is_empty());
        let e = app.recipe.entities.last().expect("パスができる");
        assert_eq!(e.kind, "path");
        let sp = &e.paths.as_ref().unwrap()[0];
        assert!(sp.closed && sp.nodes.len() == 3);
        assert!(sp.nodes[0].ox.is_none() && sp.nodes[1].ox.is_some());
        assert_eq!(app.canvas.tool, Tool::Select);
        // 開いたまま確定（finish_pen）
        let mut app = app_with("");
        app.canvas.tool = Tool::Pen;
        drag(&mut app, p(4.0, 4.0), p(4.0, 4.0), false);
        drag(&mut app, p(10.0, 4.0), p(10.0, 4.0), false);
        finish_pen(&mut app, false);
        let sp = &app.recipe.entities[0].paths.as_ref().unwrap()[0];
        assert!(!sp.closed && sp.nodes.len() == 2);
    }

    #[test]
    fn selecting_a_node_and_alt_breaking_a_smooth_handle() {
        let mut app = app_with(
            r#"{ "id": "w", "type": "path", "paths": [ { "nodes": [
                 { "x": 2, "y": 12 },
                 { "x": 12, "y": 4, "ix": 8, "iy": 4, "ox": 16, "oy": 4 },
                 { "x": 22, "y": 12 } ] } ] }"#,
        );
        app.selected = Some(0);
        // 節点を押すと選ばれる（動かさなければ形は変わらない）
        drag(&mut app, p(12.0, 4.0), p(12.0, 4.0), false);
        assert_eq!(app.canvas.node_sel, Some((0, 0, 1)));
        assert_eq!(app.node_selected(), Some((0, 0, 1)));
        // 何もないところを押すと外れる
        drag(&mut app, p(12.0, 20.0), p(12.0, 20.0), false);
        assert_eq!(app.canvas.node_sel, None);
        // 取っ手: ふつうは反対側も回る、Alt なら片方だけ
        app.selected = Some(0);
        drag(&mut app, p(16.0, 4.0), p(16.0, 8.0), false);
        let n = &app.recipe.entities[0].paths.as_ref().unwrap()[0].nodes[1];
        assert_eq!((lit(&n.ix), lit(&n.iy)), (9.1716, 1.1716), "一直線のまま反対へ（長さ 4 のまま）");
        assert_eq!(app.canvas.node_sel, Some((0, 0, 1)), "取っ手を押しても、その節点が選ばれる");
        drag_with(&mut app, p(9.1716, 1.1716), p(6.0, 2.0), egui::Modifiers { alt: true, ..Default::default() });
        let n = &app.recipe.entities[0].paths.as_ref().unwrap()[0].nodes[1];
        assert_eq!((lit(&n.ix), lit(&n.iy), lit(&n.ox), lit(&n.oy)), (6.0, 2.0, 16.0, 8.0), "Alt なら反対側はそのまま");
    }

    #[test]
    fn text_becomes_a_selected_path() {
        let Ok(font) = std::fs::read("C:/Windows/Fonts/arial.ttf") else {
            eprintln!("arial.ttf がないので飛ばします");
            return;
        };
        let mut app = app_with("");
        app.add_text_path(&font, "Hi", 12.0, 2.0, 18.0);
        let e = app.recipe.entities.last().expect("文字のパス");
        assert_eq!((e.kind.as_str(), e.id.as_str()), ("path", "text1"));
        assert_eq!(app.selected, Some(app.recipe.entities.len() - 1));
        assert!(app.ev.entities.last().unwrap().is_ok());
        // フォントでないものは知らせだけ
        let n = app.recipe.entities.len();
        app.add_text_path(b"xx", "A", 12.0, 0.0, 0.0);
        assert_eq!(app.recipe.entities.len(), n);
    }

    #[test]
    fn quick_clicks_place_points() {
        for moved_first in [true, false] {
            let mut app = app_with("");
            app.canvas.tool = Tool::Curve;
            quick_click(&mut app, p(4.0, 4.0), moved_first);
            quick_click(&mut app, p(10.0, 6.0), moved_first);
            assert_eq!(app.canvas.clicks.len(), 2, "moved_first={moved_first}");
        }
    }

    fn lit(n: &Option<Num>) -> f64 {
        match n {
            Some(Num::Lit(v)) => *v,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn ctrl_locks_new_line_to_an_axis_and_rect_to_square() {
        let mut app = app_with("");
        app.canvas.tool = Tool::Line;
        drag(&mut app, p(4.0, 4.0), p(16.0, 7.0), true);
        let l = app.recipe.entities.last().expect("直線ができる");
        assert_eq!((lit(&l.y1), lit(&l.y2)), (4.0, 4.0), "横に固定");
        assert_eq!(lit(&l.x2), 16.0);
        // Ctrl なしなら斜めのまま
        let mut app = app_with("");
        app.canvas.tool = Tool::Line;
        drag(&mut app, p(4.0, 4.0), p(16.0, 7.0), false);
        assert_eq!(lit(&app.recipe.entities.last().unwrap().y2), 7.0);
        // 矩形は正方形
        let mut app = app_with("");
        app.canvas.tool = Tool::Rect;
        drag(&mut app, p(4.0, 4.0), p(14.0, 8.0), true);
        let r = app.recipe.entities.last().unwrap();
        assert_eq!((lit(&r.w), lit(&r.h)), (10.0, 10.0));
    }

    #[test]
    fn ctrl_locks_to_45_degrees() {
        // 直線: 斜めに引くと 45° の線（グリッド 0.5 に乗る）
        let mut app = app_with("");
        app.canvas.tool = Tool::Line;
        drag(&mut app, p(4.0, 4.0), p(12.0, 11.3), true);
        let l = app.recipe.entities.last().unwrap();
        let (dx, dy) = (lit(&l.x2) - 4.0, lit(&l.y2) - 4.0);
        assert!((dx - dy).abs() < 1e-9 && dx > 7.0, "45° の線: {dx} {dy}");
        assert_eq!((dx * 2.0).fract(), 0.0, "グリッドに乗る: {dx}");
        // 図形の移動も斜め 45°
        let mut app = app_with(r#"{ "id": "l", "type": "line", "x1": 4, "y1": 12, "x2": 10, "y2": 12 }"#);
        app.selected = Some(0);
        drag(&mut app, p(7.0, 12.0), p(10.2, 8.6), true);
        let l = &app.recipe.entities[0];
        let (dx, dy) = (lit(&l.x1) - 4.0, lit(&l.y1) - 12.0);
        assert!((dx + dy).abs() < 1e-9 && dx > 2.0, "右上へ 45°: {dx} {dy}");
        // 斜めに固定したまま吸着: 吸着先を 45° の線に下ろした点
        let mut app = app_with(r#"{ "id": "a", "type": "line", "x1": 4, "y1": 4, "x2": 4, "y2": 4 }, { "id": "b", "type": "line", "x1": 20, "y1": 2, "x2": 15.2, "y2": 15.4 }"#);
        app.canvas.tool = Tool::Line;
        drag(&mut app, p(4.0, 4.0), p(15.0, 15.2), true);
        let l = app.recipe.entities.last().unwrap();
        assert_eq!((lit(&l.x1), lit(&l.y1)), (4.0, 4.0));
        assert!((lit(&l.x2) - 15.3).abs() < 1e-9 && (lit(&l.y2) - 15.3).abs() < 1e-9, "{} {}", lit(&l.x2), lit(&l.y2));
    }

    #[test]
    fn ctrl_locks_moving_a_shape_and_a_point() {
        // 選んだ図形の本体を Ctrl で押してドラッグ: 横だけに動く（2 つ目の選択にはならない）
        let mut app = app_with(r#"{ "id": "l", "type": "line", "x1": 4, "y1": 12, "x2": 20, "y2": 12 }"#);
        app.selected = Some(0);
        drag(&mut app, p(12.0, 12.0), p(15.0, 13.0), true);
        let l = &app.recipe.entities[0];
        assert_eq!((lit(&l.x1), lit(&l.y1), lit(&l.x2), lit(&l.y2)), (7.0, 12.0, 23.0, 12.0));
        assert_eq!(app.selected2, None);
        // 点（端）を Ctrl でドラッグ: 縦だけに動く
        let mut app = app_with(r#"{ "id": "l", "type": "line", "x1": 4, "y1": 12, "x2": 20, "y2": 12 }"#);
        app.selected = Some(0);
        drag(&mut app, p(20.0, 12.0), p(21.0, 4.0), true);
        let l = &app.recipe.entities[0];
        assert_eq!((lit(&l.x2), lit(&l.y2)), (20.0, 4.0));
    }

    #[test]
    fn marquee_shift_click_and_group_move() {
        let shapes = r#"{ "id": "a", "type": "circle", "cx": 6, "cy": 6, "r": 2 },
                        { "id": "b", "type": "rect", "x": 10, "y": 4, "w": 4, "h": 4 },
                        { "id": "c", "type": "ellipse", "cx": 18, "cy": 18, "rx": 3, "ry": 2 }"#;
        let mut app = app_with(shapes);
        // 範囲選択: a と b がすっかり入る（c は入らない）
        drag(&mut app, p(1.0, 1.0), p(15.0, 10.0), false);
        assert_eq!(app.selection(), vec![0, 1]);
        // Shift+クリックで c を足し、もう一度で外す
        let shift = egui::Modifiers { shift: true, ..Default::default() };
        drag_with(&mut app, p(21.0, 18.0), p(21.0, 18.0), shift);
        assert_eq!(app.selection(), vec![0, 1, 2]);
        drag_with(&mut app, p(21.0, 18.0), p(21.0, 18.0), shift);
        assert_eq!(app.selection(), vec![0, 1]);
        // まとめて動かす（押した b の動きを a にもそのまま）
        drag(&mut app, p(14.0, 6.0), p(16.0, 9.0), false);
        let (a, b) = (&app.recipe.entities[0], &app.recipe.entities[1]);
        assert_eq!((lit(&a.cx), lit(&a.cy)), (8.0, 9.0));
        assert_eq!((lit(&b.x), lit(&b.y)), (12.0, 7.0));
        assert_eq!(app.selection(), vec![0, 1], "動かしたあとも選択はそのまま");
        // 選んでいる中の 1 つをクリックだけすると、それだけになる
        drag(&mut app, p(8.0, 11.0), p(8.0, 11.0), false);
        assert_eq!(app.selection(), vec![0]);
        // 何もないところをクリックすると選択が外れる
        drag(&mut app, p(1.0, 22.0), p(1.0, 22.0), false);
        assert!(app.selection().is_empty());
    }

    #[test]
    fn group_move_names_each_shape_with_fixed_fields() {
        let mut app = app_with(
            r#"{ "id": "a", "type": "circle", "cx": 6, "cy": 6, "r": 2 },
               { "id": "b", "type": "line", "x1": "@a.cx", "y1": 12, "x2": 14, "y2": 12 }"#,
        );
        app.set_selection(&[0, 1], None);
        drag(&mut app, p(6.0, 8.0), p(8.0, 8.0), false);
        let (ok, msg, _) = app.status.clone().expect("知らせが出る");
        assert!(!ok && msg.contains("「b」の x1") && !msg.contains("「a」の"), "{msg}");
        assert_eq!(lit(&app.recipe.entities[1].x2), 16.0, "数値の項目は一緒に動く");
    }

    #[test]
    fn copy_paste_and_delete_several() {
        let mut app = app_with(
            r#"{ "id": "a", "type": "circle", "cx": 6, "cy": 6, "r": 2 },
               { "id": "b", "type": "rect", "x": 10, "y": 4, "w": 4, "h": 4 }"#,
        );
        app.set_selection(&[0, 1], None);
        let text = vmon_core::clip::copy_entities(&app.recipe, &app.selection());
        app.paste_text(&text);
        assert_eq!(app.recipe.entities.len(), 4);
        assert_eq!(app.selection(), vec![2, 3], "貼り付けた図形を選ぶ");
        assert_eq!(lit(&app.recipe.entities[2].cx), 7.0, "1 ずらす");
        app.delete_entities(&app.selection());
        assert_eq!(app.recipe.entities.len(), 2);
        assert!(app.selection().is_empty());
        // 図形でない文字を貼っても何も変えない
        app.paste_text("hello");
        assert_eq!(app.recipe.entities.len(), 2);
        assert!(!app.status.as_ref().unwrap().0);
    }

    #[test]
    fn ctrl_click_on_another_shape_still_picks_the_second() {
        let mut app = app_with(r#"{ "id": "a", "type": "line", "x1": 4, "y1": 6, "x2": 20, "y2": 6 }, { "id": "b", "type": "line", "x1": 4, "y1": 18, "x2": 20, "y2": 18 }"#);
        app.selected = Some(0);
        let before = app.recipe.clone();
        drag(&mut app, p(12.0, 18.0), p(12.0, 18.0), true);
        assert_eq!(app.selected2, Some(1));
        assert_eq!(app.recipe, before);
    }

    #[test]
    fn drawing_snaps_to_intersections_and_onto_lines() {
        let shapes = r#"{ "id": "h", "type": "line", "x1": 2, "y1": 10, "x2": 22, "y2": 10 },
                        { "id": "v", "type": "line", "x1": 7.3, "y1": 2, "x2": 7.3, "y2": 22 }"#;
        // 交点から線の上へ
        let mut app = app_with(shapes);
        app.canvas.tool = Tool::Line;
        drag(&mut app, p(7.4, 10.1), p(15.8, 10.2), false);
        let e = app.recipe.entities.last().unwrap();
        assert_eq!((lit(&e.x1), lit(&e.y1)), (7.3, 10.0), "交点");
        assert_eq!((lit(&e.x2), lit(&e.y2)), (15.8, 10.0), "線の上（x はそのまま、y は線に乗る）");
        // 「線・交点にも」を切ると、グリッドに丸める
        let mut app = app_with(shapes);
        app.settings.curve_snap = false;
        app.canvas.tool = Tool::Line;
        drag(&mut app, p(7.4, 10.1), p(15.8, 10.2), false);
        let e = app.recipe.entities.last().unwrap();
        assert_eq!((lit(&e.x1), lit(&e.y1), lit(&e.x2)), (7.5, 10.0, 16.0));
        // Ctrl の固定中は線の上へは吸着しない（固定した向きのまま）
        let mut app = app_with(shapes);
        app.canvas.tool = Tool::Line;
        drag(&mut app, p(12.0, 4.0), p(7.5, 8.6), true);
        let e = app.recipe.entities.last().unwrap();
        let (dx, dy) = (lit(&e.x2) - 12.0, lit(&e.y2) - 4.0);
        assert!((dx.abs() - dy.abs()).abs() < 1e-9 || dx.abs() < 1e-9 || dy.abs() < 1e-9, "{dx} {dy}");
    }

    #[test]
    fn snaps_to_points_of_other_shapes() {
        let base = r#"{ "id": "a", "type": "line", "x1": 2, "y1": 2.7, "x2": 8.3, "y2": 2.7 }, { "id": "box", "type": "rect", "x": 4, "y": 10, "w": 10, "h": 6 }"#;
        // 直線の作図は、矩形の角 (14, 16) から始まる（少し外して押しても）
        let mut app = app_with(base);
        app.canvas.tool = Tool::Line;
        drag(&mut app, p(14.2, 15.8), p(20.0, 20.0), false);
        let l = app.recipe.entities.last().unwrap();
        assert_eq!((lit(&l.x1), lit(&l.y1)), (14.0, 16.0));
        // 点のドラッグは、グリッドにない点 (8.3, 2.7) にもちょうど乗る
        let mut app = app_with(&format!(r#"{base}, {{ "id": "b", "type": "line", "x1": 20, "y1": 20, "x2": 16, "y2": 8 }}"#));
        app.selected = Some(2);
        drag(&mut app, p(16.0, 8.0), p(8.45, 2.55), false);
        let b = &app.recipe.entities[2];
        assert_eq!((lit(&b.x2), lit(&b.y2)), (8.3, 2.7));
        // 図形の移動: 円の中心が a の端 (8.3, 2.7) に乗る
        let mut app = app_with(&format!(r#"{base}, {{ "id": "c", "type": "circle", "cx": 18, "cy": 6, "r": 2 }}"#));
        app.selected = Some(2);
        drag(&mut app, p(18.0, 8.0), p(8.4, 4.6), false);
        let c = &app.recipe.entities[2];
        assert_eq!((lit(&c.cx), lit(&c.cy)), (8.3, 2.7));
        // Alt を押している間は吸着しない（グリッドも切れる）
        let mut app = app_with(&format!(r#"{base}, {{ "id": "b", "type": "line", "x1": 20, "y1": 20, "x2": 16, "y2": 8 }}"#));
        app.selected = Some(2);
        drag_with(&mut app, p(16.0, 8.0), p(8.45, 2.55), egui::Modifiers { alt: true, ..Default::default() });
        let b = &app.recipe.entities[2];
        assert!((lit(&b.x2) - 8.3).abs() > 1e-6, "吸着していない");
        // 設定で切ると、グリッドだけ
        let mut app = app_with(&format!(r#"{base}, {{ "id": "b", "type": "line", "x1": 20, "y1": 20, "x2": 16, "y2": 8 }}"#));
        app.selected = Some(2);
        app.settings.object_snap = false;
        drag(&mut app, p(16.0, 8.0), p(8.45, 2.55), false);
        let b = &app.recipe.entities[2];
        assert_eq!((lit(&b.x2), lit(&b.y2)), (8.5, 2.5));
    }

    #[test]
    fn ctrl_locks_polyline_points_to_the_previous_point() {
        let mut app = app_with("");
        app.canvas.tool = Tool::Polyline;
        drag(&mut app, p(4.0, 4.0), p(4.0, 4.0), false);
        drag(&mut app, p(10.0, 6.0), p(10.0, 6.0), true);
        drag(&mut app, p(11.0, 15.0), p(11.0, 15.0), true);
        assert_eq!(app.canvas.clicks, vec![p(4.0, 4.0), p(10.0, 4.0), p(10.0, 15.0)]);
    }

    #[test]
    fn curve_tool_makes_a_smooth_path_and_its_handles_drag() {
        let mut app = app_with("");
        app.canvas.tool = Tool::Curve;
        for q in [p(4.0, 12.0), p(12.0, 4.0), p(20.0, 12.0), p(12.0, 20.0), p(4.0, 12.0)] {
            drag(&mut app, q, q, false);
        }
        finish_click_tool(&mut app);
        let e = app.recipe.entities.last().expect("パスができる").clone();
        assert_eq!(e.kind, "path");
        let sp = &e.paths.as_ref().unwrap()[0];
        assert!(sp.closed, "最初の点に重ねたら閉じる");
        assert_eq!(sp.nodes.len(), 4);
        // なめらか: 上の節点 (12,4) の取っ手は水平（前 (4,12) と次 (20,12) の向き）
        assert_eq!((lit(&sp.nodes[1].ix), lit(&sp.nodes[1].iy), lit(&sp.nodes[1].ox)), (9.3333, 4.0, 14.6667));
        let i = app.recipe.entities.len() - 1;
        assert_eq!(app.selected, Some(i));
        assert!(app.ev.entities[i].as_ref().unwrap().geom.contains(p(12.0, 12.0)));
        // 取っ手をドラッグ
        drag(&mut app, p(14.6667, 4.0), p(16.0, 2.0), false);
        let n1 = &app.recipe.entities[i].paths.as_ref().unwrap()[0].nodes[1];
        assert_eq!((lit(&n1.ox), lit(&n1.oy)), (16.0, 2.0));
        assert_eq!((lit(&n1.ix), lit(&n1.iy)), (9.6148, 5.1926), "なめらかな節点なので、入る側も一直線のまま回る");
        // 節点をドラッグすると取っ手も一緒に動く
        drag(&mut app, p(12.0, 4.0), p(12.0, 6.0), false);
        let n1 = &app.recipe.entities[i].paths.as_ref().unwrap()[0].nodes[1];
        assert_eq!((lit(&Some(n1.y.clone())), lit(&n1.iy), lit(&n1.oy)), (6.0, 7.1926, 4.0));
    }

    #[test]
    fn merging_the_selection_into_a_path_hides_the_originals() {
        let mut app = app_with(
            r#"{ "id": "a", "type": "circle", "cx": 6, "cy": 6, "r": 3 },
               { "id": "b", "type": "line", "x1": 2, "y1": 18, "x2": 20, "y2": 18 },
               { "id": "c", "type": "rect", "x": 14, "y": 2, "w": 6, "h": 6 }"#,
        );
        app.set_selection(&[0, 1], None);
        app.merge_to_path();
        assert_eq!(app.recipe.entities.len(), 4);
        let m = &app.recipe.entities[3];
        assert_eq!((m.kind.as_str(), m.id.as_str()), ("path", "merged1"));
        assert!(app.recipe.entities[0].hidden && app.recipe.entities[1].hidden && !app.recipe.entities[2].hidden);
        assert_eq!(app.selected, Some(3));
        assert!(app.ev.entities[3].as_ref().unwrap().geom.contains(p(10.0, 18.0)), "線の輪郭が入る");
        let (ok, msg, _) = app.status.clone().unwrap();
        assert!(ok && msg.contains("元の 2 個"), "{msg}");
        // 広げた形を足す（元はそのまま）
        app.set_selection(&[2], None);
        app.add_offset_path(1.0, false);
        let g = app.recipe.entities.last().unwrap();
        assert_eq!(g.id, "grown1");
        assert!(!app.recipe.entities[2].hidden);
        assert!(app.ev.entities[4].as_ref().unwrap().geom.contains(p(13.2, 1.2)), "矩形の線（幅 2）の外側からさらに 1");
        app.add_offset_path(-9.0, false);
        assert_eq!(app.recipe.entities.len(), 5, "縮めすぎたら足さない");
        assert!(!app.status.clone().unwrap().0);
    }

    #[test]
    fn circle_and_ellipse_drawing() {
        // 楕円: 中心から角へ
        let mut app = app_with("");
        app.canvas.tool = Tool::Ellipse;
        drag(&mut app, p(12.0, 12.0), p(18.0, 15.0), false);
        let e = app.recipe.entities.last().expect("楕円ができる");
        assert_eq!(e.kind, "ellipse");
        assert_eq!((lit(&e.cx), lit(&e.cy), lit(&e.rx), lit(&e.ry)), (12.0, 12.0, 6.0, 3.0));
        // Ctrl なら円（rx = ry）
        let mut app = app_with("");
        app.canvas.tool = Tool::Ellipse;
        drag(&mut app, p(12.0, 12.0), p(18.0, 15.0), true);
        let e = app.recipe.entities.last().unwrap();
        assert_eq!((lit(&e.rx), lit(&e.ry)), (6.0, 6.0));
        // 円: 斜めにドラッグすると半径は半端、Ctrl ならグリッドの刻み（0.5）
        let mut app = app_with("");
        app.canvas.tool = Tool::Circle;
        drag(&mut app, p(12.0, 12.0), p(15.0, 14.0), true);
        let c = app.recipe.entities.last().unwrap();
        assert_eq!(lit(&c.r), 3.5, "√13 ≈ 3.61 → 3.5");
        // 楕円の角は、ほかの図形の点に吸着する
        let mut app = app_with(r#"{ "id": "a", "type": "line", "x1": 2, "y1": 2.7, "x2": 18.3, "y2": 15.2 }"#);
        app.canvas.tool = Tool::Ellipse;
        drag(&mut app, p(12.0, 12.0), p(18.4, 15.1), false);
        let e = app.recipe.entities.last().unwrap();
        assert!((lit(&e.rx) - 6.3).abs() < 1e-9 && (lit(&e.ry) - 3.2).abs() < 1e-9, "{} {}", lit(&e.rx), lit(&e.ry));
    }

    #[test]
    fn star_tool_and_polygon_vertex_rotates() {
        // 星: 中心から外側の頂点へ。角 5 つ、内側の半径は 0.45 倍
        let mut app = app_with("");
        app.canvas.tool = Tool::Star;
        drag(&mut app, p(12.0, 12.0), p(12.0, 2.0), false);
        let e = app.recipe.entities.last().expect("星ができる");
        assert_eq!(e.kind, "polygon");
        assert_eq!((lit(&e.r), lit(&e.sides), lit(&e.inner), lit(&e.rotation)), (10.0, 5.0, 4.5, -90.0));
        assert!(e.id.starts_with("star"), "{}", e.id);
        // 多角形の頂点の点: 動かすと大きさと向きが変わる（スナップ中の向きは 15° 刻み）
        let mut app = app_with(r#"{ "id": "hex", "type": "polygon", "cx": 12, "cy": 12, "r": 6, "sides": 6 }"#);
        app.selected = Some(0);
        drag(&mut app, p(12.0, 6.0), p(18.1, 11.6), false);
        let e = &app.recipe.entities[0];
        assert_eq!(lit(&e.rotation), 0.0, "-3.7° → 0°");
        assert_eq!(lit(&e.r), 6.0);
        // 向きが式なら大きさだけ変わる
        let r = Recipe::from_json_str(
            r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
                 "parameters": { "a": -90 },
                 "entities": [{ "id": "hex", "type": "polygon", "cx": 12, "cy": 12, "r": 6, "sides": 6, "rotation": "$a" }] }"#,
        )
        .unwrap();
        let mut app = VectorMonApp::with_state(Settings::default(), r);
        app.selected = Some(0);
        drag(&mut app, p(12.0, 6.0), p(16.0, 4.0), false);
        let e = &app.recipe.entities[0];
        assert!(matches!(e.rotation, Some(Num::Expr(_))));
        assert_eq!(lit(&e.r), 9.0, "√(16+64) ≈ 8.94 → 9");
    }

    #[test]
    fn polygon_drawing_snaps_and_ctrl_locks_the_vertex() {
        let rot = |e: &vmon_core::recipe::Entity| lit(&e.rotation);
        // 中心から最初の頂点へ: r は距離、rotation は向き
        let mut app = app_with("");
        app.canvas.tool = Tool::Polygon;
        drag(&mut app, p(12.0, 12.0), p(12.0, 4.0), false);
        let e = app.recipe.entities.last().expect("多角形ができる");
        assert_eq!(e.kind, "polygon");
        assert_eq!((lit(&e.cx), lit(&e.cy), lit(&e.r), rot(e)), (12.0, 12.0, 8.0, -90.0));
        assert_eq!(lit(&e.sides), POLYGON_SIDES as f64);
        // Ctrl: 頂点の向きを 45° 刻みに（(17, 6.5) → 右上 45°）
        let mut app = app_with("");
        app.canvas.tool = Tool::Polygon;
        drag(&mut app, p(12.0, 12.0), p(17.0, 6.5), true);
        let e = app.recipe.entities.last().unwrap();
        assert!((rot(e) + 45.0).abs() < 1e-9, "rotation = {}", rot(e));
        // 頂点はほかの図形の点に吸着する（矩形の角 (14, 16)）
        let mut app = app_with(r#"{ "id": "box", "type": "rect", "x": 4, "y": 10, "w": 10, "h": 6 }"#);
        app.canvas.tool = Tool::Polygon;
        drag(&mut app, p(9.0, 13.0), p(14.2, 15.8), false);
        let e = app.recipe.entities.last().unwrap();
        let v0 = vmon_core::geom::polygon_points(p(lit(&e.cx), lit(&e.cy)), lit(&e.r), 6, rot(e), None)[0];
        // 値は小数 4 桁に丸めて書くので、頂点のずれはその分（1e-4 程度）
        assert!(v0.dist(p(14.0, 16.0)) < 1e-3, "頂点 {v0:?}");
        // 中心は、ほかの多角形の中心に吸着する（多角形の中心も吸着先）
        let mut app = app_with(r#"{ "id": "hex", "type": "polygon", "cx": 10.3, "cy": 10.7, "r": 4, "sides": 6 }"#);
        app.canvas.tool = Tool::Polygon;
        drag(&mut app, p(10.4, 10.6), p(10.4, 3.0), false);
        let e = app.recipe.entities.last().unwrap();
        assert_eq!((lit(&e.cx), lit(&e.cy)), (10.3, 10.7));
    }

    #[test]
    fn moving_a_shape_snaps_to_a_polygon_center_and_shift_adjusts_its_radius() {
        // 円を動かすと、中心が多角形の中心に乗る
        let mut app = app_with(
            r#"{ "id": "hex", "type": "polygon", "cx": 10.3, "cy": 10.7, "r": 4, "sides": 6 },
               { "id": "c", "type": "circle", "cx": 18, "cy": 18, "r": 2 }"#,
        );
        app.selected = Some(1);
        drag(&mut app, p(18.0, 20.0), p(10.4, 12.6), false);
        let c = &app.recipe.entities[1];
        assert_eq!((lit(&c.cx), lit(&c.cy)), (10.3, 10.7));
        // Shift: 多角形の半径の点でパラメータを動かす
        let r = Recipe::from_json_str(
            r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
                 "parameters": { "s": 6 },
                 "entities": [{ "id": "hex", "type": "polygon", "cx": 12, "cy": 12, "r": "$s", "sides": 6 }] }"#,
        )
        .unwrap();
        let mut app = VectorMonApp::with_state(Settings::default(), r);
        app.selected = Some(0);
        let shift = egui::Modifiers { shift: true, ..Default::default() };
        drag_with(&mut app, p(12.0, 6.0), p(12.0, 3.0), shift);
        match app.recipe.parameters.get("s").unwrap().value {
            Num::Lit(v) => assert!((v - 9.0).abs() < 1e-6, "s = {v}"),
            _ => panic!("数値のまま"),
        }
        assert!(matches!(app.recipe.entities[0].r, Some(Num::Expr(_))), "式は残る");
    }

    #[test]
    fn shift_drag_tells_when_a_parameter_stops_at_its_range() {
        let r = Recipe::from_json_str(
            r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
                 "parameters": { "s": { "value": 6, "min": 1, "max": 7, "step": 0.5 } },
                 "entities": [{ "id": "hex", "type": "polygon", "cx": 12, "cy": 12, "r": "$s", "sides": 6 }] }"#,
        )
        .unwrap();
        let mut app = VectorMonApp::with_state(Settings::default(), r);
        app.selected = Some(0);
        drag_with(&mut app, p(12.0, 6.0), p(12.0, 3.0), egui::Modifiers { shift: true, ..Default::default() });
        match app.recipe.parameters.get("s").unwrap().value {
            Num::Lit(v) => assert_eq!(v, 7.0, "max で止まる"),
            _ => panic!(),
        }
        let (ok, msg, _) = app.status.clone().expect("知らせが出る");
        assert!(ok && msg.contains("$s=7（上限）") && msg.contains("範囲を広げられます"), "{msg}");
    }

    #[test]
    fn shift_drag_on_ellipse_points_moves_parameters() {
        let r = Recipe::from_json_str(
            r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
                 "parameters": { "rx": 6, "ry": 3, "a": 0 },
                 "entities": [{ "id": "e", "type": "ellipse", "cx": 12, "cy": 12, "rx": "$rx", "ry": "$ry", "start": "$a", "end": 180 }] }"#,
        )
        .unwrap();
        let mut app = VectorMonApp::with_state(Settings::default(), r);
        app.selected = Some(0);
        let shift = egui::Modifiers { shift: true, ..Default::default() };
        let pv = |app: &VectorMonApp, n: &str| match app.recipe.parameters.get(n).unwrap().value {
            Num::Lit(v) => v,
            _ => f64::NAN,
        };
        // 大きさの点 (18, 15) を (20, 16) へ → rx = 8, ry = 4（式はそのまま）
        drag_with(&mut app, p(18.0, 15.0), p(20.0, 16.0), shift);
        assert_eq!((pv(&app, "rx"), pv(&app, "ry")), (8.0, 4.0));
        assert!(matches!(app.recipe.entities[0].rx, Some(Num::Expr(_))), "式は残る");
        // 始まりの角の点 (20, 12) を楕円の真下 (12, 16) へ → a = 90（角度のパラメータでも届く）
        drag_with(&mut app, p(20.0, 12.0), p(12.0, 16.0), shift);
        assert!((pv(&app, "a") - 90.0).abs() < 0.5, "a = {}", pv(&app, "a"));
    }

    #[test]
    fn arc3_snaps_and_ctrl_locks_the_chord() {
        // 始点は矩形の角 (14, 16) に吸着、通過点はそのまま、終点は Ctrl で始点から横（弦が水平）
        let mut app = app_with(r#"{ "id": "box", "type": "rect", "x": 4, "y": 10, "w": 10, "h": 6 }"#);
        app.canvas.tool = Tool::Arc3;
        drag(&mut app, p(14.2, 15.8), p(14.2, 15.8), false);
        drag(&mut app, p(18.0, 12.0), p(18.0, 12.0), false);
        drag(&mut app, p(22.0, 16.5), p(22.0, 16.5), true);
        assert!(app.canvas.clicks.is_empty(), "3 点で確定");
        let a = app.recipe.entities.last().expect("円弧ができる");
        assert_eq!(a.kind, "arc");
        let ev = vmon_core::eval::evaluate(&app.recipe);
        let Ok(ee) = &ev.entities[app.recipe.entities.len() - 1] else { panic!() };
        let (s, e) = (ee.geom.point("start").unwrap(), ee.geom.point("end").unwrap());
        let mut ends = [s, e];
        ends.sort_by(|a, b| a.x.total_cmp(&b.x));
        assert!(ends[0].dist(p(14.0, 16.0)) < 1e-6 && ends[1].dist(p(22.0, 16.0)) < 1e-6, "{ends:?}");
    }
}
