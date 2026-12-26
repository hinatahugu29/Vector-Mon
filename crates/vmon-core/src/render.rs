//! tiny-skia によるラスタライズ。キャンバス表示・実寸プレビュー・PNG 書き出しが同じ経路を通る。

use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint as SkPaint, Path, PathBuilder, Pixmap, Stroke, Transform,
};

use crate::eval::{Cap, Evaluation, Join, ResolvedStyle};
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

fn sk_paint(rgba: [u8; 4]) -> SkPaint<'static> {
    let mut paint = SkPaint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    paint.anti_alias = true;
    paint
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
        if item.construction {
            continue;
        }
        let Some(path) = geom_path(&item.geom) else {
            continue;
        };
        let t = to_transform(item.transform.then(view));
        if let Some(fill) = item.style.fill.resolve(opts.foreground) {
            pixmap.fill_path(&path, &sk_paint(fill), FillRule::Winding, t, None);
        }
        if let Some(stroke) = item.style.stroke.resolve(opts.foreground)
            && item.style.width > 0.0
        {
            pixmap.stroke_path(&path, &sk_paint(stroke), &sk_stroke(&item.style), t, None);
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
