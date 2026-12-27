//! tiny-skia によるラスタライズ。キャンバス表示・実寸プレビュー・PNG 書き出しが同じ経路を通る。

use tiny_skia::{
    Mask,
    FillRule, LineCap, LineJoin, Paint as SkPaint, Path, PathBuilder, Pixmap, Stroke, Transform,
};

use crate::eval::{BoolOp, Cap, Cut, CutShape, Evaluation, Join, ResolvedStyle, SceneItem};
use crate::geom::{Affine, Geom, arc_to_cubics, clamp_radius, norm_rect, normalized_sweep, p};

#[derive(Debug, Clone, Copy)]
pub struct RenderOptions {
    /// `currentColor` の色。
    pub foreground: [u8; 4],
    /// 背景で塗りつぶす色（None なら透明）。
    pub background: Option<[u8; 4]>,
}

impl RenderOptions {
    /// レシピの背景色を使い、前景色を指定する。
    pub fn from_eval(ev: &Evaluation, foreground: [u8; 4]) -> Self {
        Self {
            foreground,
            background: ev.background,
        }
    }
}

pub fn geom_path(g: &Geom) -> Option<Path> {
    let mut pb = PathBuilder::new();
    match g {
        Geom::Ellipse { c, rx, ry } => {
            let r = tiny_skia::Rect::from_xywh((c.x - rx.abs()) as f32, (c.y - ry.abs()) as f32, (2.0 * rx.abs()) as f32, (2.0 * ry.abs()) as f32)?;
            return PathBuilder::from_oval(r);
        }
        Geom::Path { start, segs, closed, .. } => {
            pb.move_to(start.x as f32, start.y as f32);
            for s in segs {
                match s {
                    crate::geom::Seg::Line(q) => pb.line_to(q.x as f32, q.y as f32),
                    crate::geom::Seg::Cubic { c1, c2, to } => pb.cubic_to(c1.x as f32, c1.y as f32, c2.x as f32, c2.y as f32, to.x as f32, to.y as f32),
                    crate::geom::Seg::Move(q) => pb.move_to(q.x as f32, q.y as f32),
                    crate::geom::Seg::Close(_) => pb.close(),
                    crate::geom::Seg::Arc { c, r, start, sweep } => {
                        for (c1, c2, q) in arc_to_cubics(*c, *r, *start, start + sweep) {
                            pb.cubic_to(c1.x as f32, c1.y as f32, c2.x as f32, c2.y as f32, q.x as f32, q.y as f32);
                        }
                    }
                }
            }
            if *closed {
                pb.close();
            }
        }
        Geom::Line { a, b } => {
            pb.move_to(a.x as f32, a.y as f32);
            pb.line_to(b.x as f32, b.y as f32);
        }
        Geom::Polyline { pts, closed } => {
            let first = pts.first()?;
            pb.move_to(first.x as f32, first.y as f32);
            for q in &pts[1..] {
                pb.line_to(q.x as f32, q.y as f32);
            }
            if *closed {
                pb.close();
            }
        }
        Geom::Circle { c, r } => {
            if *r <= 0.0 {
                return None;
            }
            pb.move_to((c.x + r) as f32, c.y as f32);
            for (c1, c2, e) in arc_to_cubics(*c, *r, 0.0, 360.0) {
                pb.cubic_to(
                    c1.x as f32,
                    c1.y as f32,
                    c2.x as f32,
                    c2.y as f32,
                    e.x as f32,
                    e.y as f32,
                );
            }
            pb.close();
        }
        Geom::Arc { c, r, start, end } => {
            let (s, e) = normalized_sweep(*start, *end);
            if *r <= 0.0 || e - s <= 0.0 {
                return None;
            }
            let (sn, cs) = s.to_radians().sin_cos();
            pb.move_to((c.x + r * cs) as f32, (c.y + r * sn) as f32);
            for (c1, c2, q) in arc_to_cubics(*c, *r, s, e) {
                pb.cubic_to(
                    c1.x as f32,
                    c1.y as f32,
                    c2.x as f32,
                    c2.y as f32,
                    q.x as f32,
                    q.y as f32,
                );
            }
        }
        Geom::Rect { x, y, w, h, r } => {
            let (x, y, w, h) = norm_rect(*x, *y, *w, *h);
            let r = clamp_radius(*r, w, h);
            if w <= 0.0 && h <= 0.0 {
                return None;
            }
            if r <= 1e-9 {
                pb.move_to(x as f32, y as f32);
                pb.line_to((x + w) as f32, y as f32);
                pb.line_to((x + w) as f32, (y + h) as f32);
                pb.line_to(x as f32, (y + h) as f32);
                pb.close();
            } else {
                pb.move_to((x + r) as f32, y as f32);
                let corners: [(crate::geom::P, f64); 4] = [
                    (p(x + w - r, y + r), -90.0),
                    (p(x + w - r, y + h - r), 0.0),
                    (p(x + r, y + h - r), 90.0),
                    (p(x + r, y + r), 180.0),
                ];
                for (c, a0) in &corners {
                    let (sn, cs) = a0.to_radians().sin_cos();
                    pb.line_to((c.x + r * cs) as f32, (c.y + r * sn) as f32);
                    for (c1, c2, q) in arc_to_cubics(*c, r, *a0, a0 + 90.0) {
                        pb.cubic_to(
                            c1.x as f32,
                            c1.y as f32,
                            c2.x as f32,
                            c2.y as f32,
                            q.x as f32,
                            q.y as f32,
                        );
                    }
                }
                pb.close();
            }
        }
    }
    pb.finish()
}

fn to_transform(a: Affine) -> Transform {
    let [a, b, c, d, e, f] = a.0;
    Transform::from_row(a as f32, b as f32, c as f32, d as f32, e as f32, f as f32)
}

fn with_opacity(c: [u8; 4], o: f64) -> [u8; 4] {
    [c[0], c[1], c[2], (c[3] as f64 * o.clamp(0.0, 1.0)).round() as u8]
}

fn sk_paint(rgba: [u8; 4]) -> SkPaint<'static> {
    let mut paint = SkPaint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    paint.anti_alias = true;
    paint
}

/// スタイルの線の設定を tiny-skia の Stroke にする（輪郭化でも同じ規則を使う）。
pub fn sk_stroke_of(s: &ResolvedStyle) -> Stroke {
    sk_stroke(s)
}

fn sk_stroke(s: &ResolvedStyle) -> Stroke {
    Stroke {
        width: s.width as f32,
        line_cap: match s.cap {
            Cap::Butt => LineCap::Butt,
            Cap::Round => LineCap::Round,
            Cap::Square => LineCap::Square,
        },
        line_join: match s.join {
            Join::Miter => LineJoin::Miter,
            Join::Round => LineJoin::Round,
            Join::Bevel => LineJoin::Bevel,
        },
        miter_limit: 4.0,
        ..Stroke::default()
    }
}


/// 型の 1 図形の「覆う範囲」を作る線の太さ: 描かれる線の太さ ＋ すき間 × 2。
pub fn cut_stroke_width(s: &CutShape, gap: f64) -> f64 {
    let painted = if s.style.stroke != crate::eval::Paint::None { s.style.width.max(0.0) } else { 0.0 };
    painted + 2.0 * gap.max(0.0)
}

/// 型の範囲を作る線の設定。描かれる線がなくすき間だけのときは、丸い角・端で外側へ広げる。
pub fn cut_style(s: &CutShape, gap: f64) -> ResolvedStyle {
    let mut st = s.style;
    let painted = s.style.stroke != crate::eval::Paint::None && s.style.width > 0.0;
    st.width = cut_stroke_width(s, gap);
    if !painted {
        st.cap = Cap::Round;
        st.join = Join::Round;
    }
    st
}

fn scale_of(a: Affine) -> f32 {
    let [a, b, c, d, ..] = a.0;
    ((a * d - b * c).abs().sqrt()).max(1e-6) as f32
}

/// 型の範囲（閉じた図形は内側、線は描かれる太さ、さらに gap だけ外側）を mask に塗る。
fn fill_cut_area(mask: &mut Mask, cut: &Cut, extra: Affine, view: Affine) {
    for s in &cut.shapes {
        let Some(path) = geom_path(&s.geom) else { continue };
        let world = s.transform.then(extra);
        let t = to_transform(world.then(view));
        if s.geom.is_closed() {
            mask.fill_path(&path, FillRule::Winding, true, t);
        }
        let st = cut_style(s, cut.gap);
        if st.width > 0.0
            && let Some(sp) = path.stroke(&sk_stroke(&st), scale_of(world.then(view)))
        {
            mask.fill_path(&sp, FillRule::Winding, true, t);
        }
    }
}

/// 図形に掛かる切り抜きをまとめた mask（掛かっていなければ None）。
fn item_mask(ev: &Evaluation, item: &SceneItem, view: Affine, w: u32, h: u32) -> Option<Mask> {
    let mut combined: Option<Mask> = None;
    for cr in &item.cuts {
        let cut = ev.cuts.get(cr.cut)?;
        let mut m = Mask::new(w, h)?;
        fill_cut_area(&mut m, cut, cr.transform, view);
        if cut.op == BoolOp::Subtract {
            m.invert();
        }
        combined = Some(match combined {
            None => m,
            Some(mut c) => {
                for (a, b) in c.data_mut().iter_mut().zip(m.data()) {
                    *a = ((*a as u16 * *b as u16 + 127) / 255) as u8;
                }
                c
            }
        });
    }
    combined
}
/// 評価結果を pixmap へ描く。`view` はワールド（アイコン座標）→ ピクセルの変換。
pub fn draw_into(pixmap: &mut Pixmap, ev: &Evaluation, view: Affine, opts: &RenderOptions) {
    if let Some(bg) = opts.background {
        // キャンバスの範囲だけ塗る
        if let Some(path) = geom_path(&Geom::Rect {
            x: 0.0,
            y: 0.0,
            w: ev.width,
            h: ev.height,
            r: 0.0,
        }) {
            pixmap.fill_path(&path, &sk_paint(bg), FillRule::Winding, to_transform(view), None);
        }
    }
    for item in &ev.scene {
        if item.construction || item.cutter {
            continue;
        }
        let Some(path) = geom_path(&item.geom) else {
            continue;
        };
        let t = to_transform(item.transform.then(view));
        let mask = item_mask(ev, item, view, pixmap.width(), pixmap.height());
        if let Some(fill) = item.style.fill.resolve(opts.foreground) {
            pixmap.fill_path(&path, &sk_paint(with_opacity(fill, item.style.opacity)), FillRule::Winding, t, mask.as_ref());
        }
        if let Some(stroke) = item.style.stroke.resolve(opts.foreground)
            && item.style.width > 0.0
        {
            pixmap.stroke_path(&path, &sk_paint(with_opacity(stroke, item.style.opacity)), &sk_stroke(&item.style), t, mask.as_ref());
        }
    }
}

/// 任意の変換で `w x h` ピクセルへ描き、プリマルチプライド RGBA を返す（キャンバス表示用）。
pub fn render_view(ev: &Evaluation, w: u32, h: u32, view: Affine, opts: &RenderOptions) -> Option<Vec<u8>> {
    let mut pixmap = Pixmap::new(w.clamp(1, 8192), h.clamp(1, 8192))?;
    draw_into(&mut pixmap, ev, view, opts);
    Some(pixmap.take())
}

/// キャンバス全体を、長辺が `size` ピクセルになるように描く。
pub fn render_icon(ev: &Evaluation, size: u32, opts: &RenderOptions) -> Option<Pixmap> {
    let size = size.clamp(1, 8192) as f64;
    let scale = size / ev.width.max(ev.height);
    let w = (ev.width * scale).round().max(1.0) as u32;
    let h = (ev.height * scale).round().max(1.0) as u32;
    let mut pixmap = Pixmap::new(w, h)?;
    draw_into(&mut pixmap, ev, Affine([scale, 0.0, 0.0, scale, 0.0, 0.0]), opts);
    Some(pixmap)
}

pub fn png_bytes(ev: &Evaluation, size: u32, opts: &RenderOptions) -> Result<Vec<u8>, String> {
    let pixmap = render_icon(ev, size, opts).ok_or("画像を作れませんでした")?;
    pixmap.encode_png().map_err(|e| format!("PNG の作成に失敗しました: {e}"))
}
