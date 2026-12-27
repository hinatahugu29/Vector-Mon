//! ブーリアン第 2 段階: 描かれる範囲を多角形の輪郭にし、切り抜きと合わせて 1 つの形に合成する。
//!
//! 線は tiny-skia の stroker で輪郭にする（画面の描画と同じ規則なので、見た目と一致する）。
//! 曲線は `tol` 以下の誤差で折れ線にする。合成は i_overlay（MIT OR Apache-2.0）で行う。
//! 正本のレシピは変えない。これは書き出し（1 本のパスの SVG）と確認用の表示のための計算。

use std::fmt::Write as _;

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::overlay::FloatOverlay;
use tiny_skia::{Path, PathSegment};

use crate::eval::{BoolOp, Cut, CutRef, Evaluation, Paint, SceneItem};
use crate::geom::{Affine, Geom, Seg, p};
use crate::recipe::{Entity, Node, Num, SubPath, fmt_num};
use crate::render::{cut_style, geom_path, sk_stroke_of};

/// 1 つの輪郭（閉じた折れ線、始点は繰り返さない）。
pub type Contour = Vec<[f64; 2]>;
/// 外周 1 つ＋穴（i_overlay の Shape と同じ形）。
pub type Shape = Vec<Contour>;

/// 既定の許容誤差（アイコン座標）。24 の 1/200 ほど。
pub const DEFAULT_TOL: f64 = 0.02;

#[derive(Debug, Clone, Default)]
pub struct Outline {
    pub shapes: Vec<Shape>,
    /// 1 色にまとめた、背景を省いた、など書き出しで変わる点。
    pub notes: Vec<String>,
}

impl Outline {
    pub fn point_count(&self) -> usize {
        self.shapes.iter().flatten().map(|c| c.len()).sum()
    }
    pub fn contour_count(&self) -> usize {
        self.shapes.iter().map(|s| s.len()).sum()
    }
    /// SVG の path データ（M … L … Z）。
    pub fn path_data(&self) -> String {
        let mut d = String::new();
        for c in self.shapes.iter().flatten() {
            for (i, q) in c.iter().enumerate() {
                let _ = write!(d, "{}{} {}", if i == 0 { "M" } else { "L" }, num3(q[0]), num3(q[1]));
            }
            d.push('Z');
        }
        d
    }
}

fn num3(v: f64) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    fmt_num(if r == 0.0 { 0.0 } else { r })
}

/// tiny-skia のパスを折れ線の輪郭にする（`t` で変換してから）。
fn flatten_path(path: &Path, t: Affine, tol: f64) -> Vec<Contour> {
    let mut out: Vec<Contour> = Vec::new();
    let mut cur: Contour = Vec::new();
    let mut last = [0.0f64; 2];
    let push = |c: &mut Contour, q: [f64; 2]| {
        let w = t.apply(crate::geom::p(q[0], q[1]));
        c.push([w.x, w.y]);
    };
    let finish = |out: &mut Vec<Contour>, cur: &mut Contour| {
        if cur.len() >= 3 {
            out.push(std::mem::take(cur));
        } else {
            cur.clear();
        }
    };
    let pt = |p: tiny_skia::Point| [p.x as f64, p.y as f64];
    let steps = |dd: f64| ((dd / tol).sqrt().ceil() as usize).clamp(1, 128);
    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(p) => {
                finish(&mut out, &mut cur);
                last = pt(p);
                push(&mut cur, last);
            }
            PathSegment::LineTo(p) => {
                last = pt(p);
                push(&mut cur, last);
            }
            PathSegment::QuadTo(p1, p) => {
                let (a, b, c) = (last, pt(p1), pt(p));
                let dd = ((a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1])) / 4.0;
                let n = steps(dd);
                for k in 1..=n {
                    let s = k as f64 / n as f64;
                    let m = 1.0 - s;
                    push(
                        &mut cur,
                        [
                            m * m * a[0] + 2.0 * m * s * b[0] + s * s * c[0],
                            m * m * a[1] + 2.0 * m * s * b[1] + s * s * c[1],
                        ],
                    );
                }
                last = c;
            }
            PathSegment::CubicTo(p1, p2, p) => {
                let (a, b, c, d) = (last, pt(p1), pt(p2), pt(p));
                let d1 = (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1]);
                let d2 = (b[0] - 2.0 * c[0] + d[0]).hypot(b[1] - 2.0 * c[1] + d[1]);
                let n = steps(0.75 * d1.max(d2));
                for k in 1..=n {
                    let s = k as f64 / n as f64;
                    let m = 1.0 - s;
                    let (w0, w1, w2, w3) = (m * m * m, 3.0 * m * m * s, 3.0 * m * s * s, s * s * s);
                    push(
                        &mut cur,
                        [
                            w0 * a[0] + w1 * b[0] + w2 * c[0] + w3 * d[0],
                            w0 * a[1] + w1 * b[1] + w2 * c[1] + w3 * d[1],
                        ],
                    );
                }
                last = d;
            }
            PathSegment::Close => finish(&mut out, &mut cur),
        }
    }
    finish(&mut out, &mut cur);
    out
}

/// 輪郭の集まりを「非ゼロ規則で塗った範囲」に正規化する（外周と穴の向きがそろう）。
fn normalize(contours: &[Contour]) -> Vec<Shape> {
    if contours.is_empty() {
        return Vec::new();
    }
    FloatOverlay::with_subj(&contours.to_vec()).overlay(OverlayRule::Subject, FillRule::NonZero)
}

fn combine(a: &[Shape], b: &[Shape], rule: OverlayRule) -> Vec<Shape> {
    match rule {
        OverlayRule::Union if a.is_empty() => return b.to_vec(),
        OverlayRule::Union if b.is_empty() => return a.to_vec(),
        OverlayRule::Difference if a.is_empty() || b.is_empty() => return a.to_vec(),
        OverlayRule::Intersect if a.is_empty() || b.is_empty() => return Vec::new(),
        _ => {}
    }
    FloatOverlay::with_subj_and_clip(&a.to_vec(), &b.to_vec()).overlay(rule, FillRule::NonZero)
}

/// 線の輪郭。`world` は線を引いた後に掛ける変換（線は図形の座標で引く。描画と同じ）。
fn stroke_area(path: &Path, style: &crate::eval::ResolvedStyle, world: Affine, tol: f64) -> Vec<Shape> {
    let [a, b, c, d, ..] = world.0;
    let scale = (a * d - b * c).abs().sqrt().max(1e-6);
    // 細かく引いた線の輪郭を、変換後の許容誤差で折る
    let Some(sp) = path.stroke(&sk_stroke_of(style), (scale / tol * 0.25) as f32) else {
        return Vec::new();
    };
    normalize(&flatten_path(&sp, world, tol))
}

/// 切り抜きの型が覆う範囲（描画の mask と同じ規則）。
fn cut_area(cut: &Cut, extra: Affine, tol: f64) -> Vec<Shape> {
    let mut area: Vec<Shape> = Vec::new();
    for s in &cut.shapes {
        let Some(path) = geom_path(&s.geom) else { continue };
        let world = s.transform.then(extra);
        if s.geom.is_closed() {
            area = combine(&area, &normalize(&flatten_path(&path, world, tol)), OverlayRule::Union);
        }
        let st = cut_style(s, cut.gap);
        if st.width > 0.0 {
            area = combine(&area, &stroke_area(&path, &st, world, tol), OverlayRule::Union);
        }
    }
    area
}

/// 評価結果の描かれる範囲を 1 つの形に合成する。
pub fn outline(ev: &Evaluation, tol: f64) -> Outline {
    outline_of(ev, None, tol)
}

/// `only` が Some なら、その図形（とモディファイアの複製）だけを合成する。
pub fn outline_of(ev: &Evaluation, only: Option<&[usize]>, tol: f64) -> Outline {
    let items = ev.scene.iter().filter(|item| !item.construction && !item.cutter && !only.is_some_and(|o| !o.contains(&item.entity)));
    let (total, mut colors) = area_of(items, &ev.cuts, tol);
    let mut notes = Vec::new();
    colors.dedup();
    if colors.len() > 1 {
        notes.push("複数の色を使っていますが、1 色（currentColor）の形にまとめました".into());
    }
    if ev.background.is_some() {
        notes.push("背景色は含めていません".into());
    }
    if ev.scene.iter().any(|i| !i.construction && !i.cutter && i.style.opacity < 1.0) {
        notes.push("不透明度（opacity）は含めていません（すべて不透明の形にしました）".into());
    }
    Outline { shapes: total, notes }
}

/// 描画単位の集まりの描かれる範囲（塗り＋線の輪郭、切り抜き済み）を 1 つに合成する。使った色も返す。
pub fn area_of<'a>(items: impl IntoIterator<Item = &'a SceneItem>, cuts: &[Cut], tol: f64) -> (Vec<Shape>, Vec<Paint>) {
    let tol = tol.max(1e-4);
    let mut colors: Vec<Paint> = Vec::new();
    let mut total: Vec<Shape> = Vec::new();
    let mut cut_cache: Vec<(CutRef, Vec<Shape>)> = Vec::new();
    for item in items {
        let Some(path) = geom_path(&item.geom) else { continue };
        let mut area: Vec<Shape> = Vec::new();
        if item.style.fill != Paint::None {
            colors.push(item.style.fill);
            area = normalize(&flatten_path(&path, item.transform, tol));
        }
        if item.style.stroke != Paint::None && item.style.width > 0.0 {
            colors.push(item.style.stroke);
            area = combine(&area, &stroke_area(&path, &item.style, item.transform, tol), OverlayRule::Union);
        }
        for cr in &item.cuts {
            let Some(cut) = cuts.get(cr.cut) else { continue };
            let shape = match cut_cache.iter().find(|(k, _)| k == cr) {
                Some((_, s)) => s.clone(),
                None => {
                    let s = cut_area(cut, cr.transform, tol);
                    cut_cache.push((*cr, s.clone()));
                    s
                }
            };
            let rule = match cut.op {
                BoolOp::Subtract => OverlayRule::Difference,
                BoolOp::Intersect => OverlayRule::Intersect,
            };
            area = combine(&area, &shape, rule);
        }
        total = combine(&total, &area, OverlayRule::Union);
    }
    (total, colors)
}

/// 合成した形を、閉じた折れ線の輪郭を並べたパスの形（`Geom::Path`）にする。形がなければ None。
pub fn shapes_to_geom(shapes: &[Shape]) -> Option<Geom> {
    let contours: Vec<&Contour> = shapes.iter().flatten().filter(|c| c.len() >= 3).collect();
    let first = contours.first()?;
    let pt = |q: &[f64; 2]| p(q[0], q[1]);
    let start = pt(&first[0]);
    let mut segs = Vec::new();
    for (k, c) in contours.iter().enumerate() {
        if k > 0 {
            segs.push(Seg::Move(pt(&c[0])));
        }
        segs.extend(c[1..].iter().map(|q| Seg::Line(pt(q))));
        segs.push(Seg::Close(pt(&c[0])));
    }
    let base = Geom::Polyline { pts: first.iter().map(pt).collect(), closed: true };
    Some(Geom::Path { start, segs, closed: false, base: Box::new(base) })
}

/// 合成した形を、レシピのパス（直線だけの閉じた部分パス）にする（ブーリアンの結果を図形に戻す）。
/// 曲線は `tol` の誤差で折れ線になり、ほぼ一直線に並んだ点は省く。塗りは currentColor、線はなし。形がなければ None。
pub fn outline_to_path(o: &Outline, id: String) -> Option<Entity> {
    let mut paths = Vec::new();
    for c in o.shapes.iter().flatten() {
        let pts = simplify_closed(c, 1e-3);
        if pts.len() >= 3 {
            let nodes = pts.iter().map(|q| Node { x: Num::lit(q[0]), y: Num::lit(q[1]), ix: None, iy: None, ox: None, oy: None, extra: Default::default() }).collect();
            paths.push(SubPath { closed: true, nodes, extra: Default::default() });
        }
    }
    if paths.is_empty() {
        return None;
    }
    let mut e = Entity::new_default("path", id);
    e.paths = Some(paths);
    e.style.fill = Some("currentColor".into());
    e.style.stroke = Some("none".into());
    Some(e)
}

/// 合成した形を外へ `d`（負なら内へ）広げた形（閉じた形のオフセット）。角は `round` なら丸く、でなければとがらせる
/// （とがりすぎる角は面取り）。i_overlay の OutlineOffset で計算する。
pub fn offset_outline(o: &Outline, d: f64, round: bool) -> Outline {
    Outline { shapes: offset_shapes(&o.shapes, d, round), notes: o.notes.clone() }
}

/// 形の集まりを外へ `d`（負なら内へ）広げる（[`offset_outline`] の中身）。
pub fn offset_shapes(shapes: &[Shape], d: f64, round: bool) -> Vec<Shape> {
    use i_overlay::mesh::float::outline::offset::OutlineOffset;
    use i_overlay::mesh::float::style::{LineJoin, OutlineStyle};
    if d.abs() < 1e-9 || shapes.is_empty() {
        return shapes.to_vec();
    }
    let join = if round { LineJoin::Round(0.1) } else { LineJoin::Miter(0.2 * std::f64::consts::PI) };
    let style = OutlineStyle::new(d).line_join(join);
    shapes.to_vec().outline(&style)
}

/// 閉じた折れ線から、前後の点を結ぶ線からのずれが `eps` 未満の点を省く。
fn simplify_closed(c: &[[f64; 2]], eps: f64) -> Vec<[f64; 2]> {
    let mut pts: Vec<[f64; 2]> = c.to_vec();
    loop {
        let n = pts.len();
        if n <= 3 {
            return pts;
        }
        let mut removed = false;
        let mut i = 0;
        while i < pts.len() && pts.len() > 3 {
            let n = pts.len();
            let (a, b, q) = (pts[(i + n - 1) % n], pts[(i + 1) % n], pts[i]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = dx.hypot(dy);
            let d = if len < 1e-12 { (q[0] - a[0]).hypot(q[1] - a[1]) } else { ((q[0] - a[0]) * dy - (q[1] - a[1]) * dx).abs() / len };
            if d < eps {
                pts.remove(i);
                removed = true;
            } else {
                i += 1;
            }
        }
        if !removed {
            return pts;
        }
    }
}

/// 合成した 1 本のパスだけの SVG（アイコンフォントや、塗りだけを扱うツール向け）。
pub fn to_outline_svg(ev: &Evaluation, title: &str, tol: f64) -> String {
    let o = outline(ev, tol);
    let mut out = String::new();
    let _ = writeln!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">"#,
        w = fmt_num(ev.width),
        h = fmt_num(ev.height)
    );
    if !title.is_empty() {
        let esc = title.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let _ = writeln!(out, "  <title>{esc}</title>");
    }
    let _ = writeln!(out, r#"  <path d="{}" fill="currentColor" fill-rule="nonzero"/>"#, o.path_data());
    out.push_str("</svg>\n");
    out
}

/// 確かめ用: 輪郭を tiny-skia で塗った画像（通常の描画と比べるため）。
pub fn render_outline(o: &Outline, ev: &Evaluation, size: u32, rgba: [u8; 4]) -> Option<tiny_skia::Pixmap> {
    let scale = size as f64 / ev.width.max(ev.height);
    let w = (ev.width * scale).round().max(1.0) as u32;
    let h = (ev.height * scale).round().max(1.0) as u32;
    let mut pm = tiny_skia::Pixmap::new(w, h)?;
    let mut pb = tiny_skia::PathBuilder::new();
    for c in o.shapes.iter().flatten() {
        for (i, q) in c.iter().enumerate() {
            if i == 0 {
                pb.move_to(q[0] as f32, q[1] as f32);
            } else {
                pb.line_to(q[0] as f32, q[1] as f32);
            }
        }
        pb.close();
    }
    if let Some(path) = pb.finish() {
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        paint.anti_alias = true;
        pm.fill_path(
            &path,
            &paint,
            tiny_skia::FillRule::Winding,
            tiny_skia::Transform::from_scale(scale as f32, scale as f32),
            None,
        );
    }
    Some(pm)
}
