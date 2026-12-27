//! SVG 書き出し。外部ソフトで扱いやすいよう、図形は rect / circle / line / polyline などの基本要素で出し、
//! モディファイアの複製は `transform` 属性で表す。

use std::fmt::Write as _;

use crate::eval::{BoolOp, CutRef, Evaluation, Paint, ResolvedStyle};
use crate::geom::{Affine, Geom, norm_rect, clamp_radius, normalized_sweep};
use crate::recipe::fmt_num;

fn paint_str(p: Paint) -> String {
    match p {
        Paint::None => "none".into(),
        Paint::Current => "currentColor".into(),
        Paint::Rgba([r, g, b, 255]) => format!("#{r:02x}{g:02x}{b:02x}"),
        Paint::Rgba([r, g, b, a]) => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
    }
}

fn n(v: f64) -> String {
    fmt_num(v)
}

/// 既定スタイルと違う属性だけを書く。
fn style_attrs(s: &ResolvedStyle, base: &ResolvedStyle) -> String {
    let mut out = String::new();
    if s.fill != base.fill {
        let _ = write!(out, r#" fill="{}""#, paint_str(s.fill));
    }
    if s.stroke != base.stroke {
        let _ = write!(out, r#" stroke="{}""#, paint_str(s.stroke));
    }
    if (s.opacity - base.opacity).abs() > 1e-9 {
        let _ = write!(out, r#" fill-opacity="{o}" stroke-opacity="{o}""#, o = n(s.opacity));
    }
    if (s.width - base.width).abs() > 1e-9 {
        let _ = write!(out, r#" stroke-width="{}""#, n(s.width));
    }
    if s.cap != base.cap {
        let _ = write!(out, r#" stroke-linecap="{}""#, s.cap.as_str());
    }
    if s.join != base.join {
        let _ = write!(out, r#" stroke-linejoin="{}""#, s.join.as_str());
    }
    out
}

fn transform_attr(t: &Affine) -> String {
    if t.is_identity() {
        return String::new();
    }
    let [a, b, c, d, e, f] = t.0;
    if (a, b, c, d) == (1.0, 0.0, 0.0, 1.0) {
        // 平行移動だけ（線形配列の複製）は読みやすい形で
        return format!(r#" transform="translate({} {})""#, n(e), n(f));
    }
    format!(
        r#" transform="matrix({} {} {} {} {} {})""#,
        n(a),
        n(b),
        n(c),
        n(d),
        n(e),
        n(f)
    )
}

fn points_str(pts: &[crate::geom::P]) -> String {
    pts.iter()
        .map(|q| format!("{},{}", n(q.x), n(q.y)))
        .collect::<Vec<_>>()
        .join(" ")
}

fn element(g: &Geom) -> Option<String> {
    Some(match g {
        Geom::Ellipse { c, rx, ry } => format!(r#"<ellipse cx="{}" cy="{}" rx="{}" ry="{}""#, n(c.x), n(c.y), n(rx.abs()), n(ry.abs())),
        Geom::Path { start, segs, closed, .. } => {
            let mut d = format!("M{} {}", n(start.x), n(start.y));
            for s in segs {
                match s {
                    crate::geom::Seg::Line(q) => {
                        let _ = write!(d, " L{} {}", n(q.x), n(q.y));
                    }
                    crate::geom::Seg::Cubic { c1, c2, to } => {
                        let _ = write!(d, " C{} {} {} {} {} {}", n(c1.x), n(c1.y), n(c2.x), n(c2.y), n(to.x), n(to.y));
                    }
                    crate::geom::Seg::Move(q) => {
                        let _ = write!(d, " M{} {}", n(q.x), n(q.y));
                    }
                    crate::geom::Seg::Close(_) => d.push_str(" Z"),
                    crate::geom::Seg::Arc { c, r, start, sweep } => {
                        // SVG の円弧は 360° を 1 回で描けないので半分ずつ
                        let parts = if sweep.abs() > 359.0 { 2 } else { 1 };
                        for k in 0..parts {
                            let a1 = start + sweep * (k + 1) as f64 / parts as f64;
                            let sw = sweep / parts as f64;
                            let (es, ec) = a1.to_radians().sin_cos();
                            let _ = write!(
                                d,
                                " A{} {} 0 {} {} {} {}",
                                n(*r),
                                n(*r),
                                if sw.abs() > 180.0 { 1 } else { 0 },
                                if sw > 0.0 { 1 } else { 0 },
                                n(c.x + r * ec),
                                n(c.y + r * es)
                            );
                        }
                    }
                }
            }
            if *closed {
                d.push_str(" Z");
            }
            format!(r#"<path d="{d}""#)
        }
        Geom::Line { a, b } => format!(
            r#"<line x1="{}" y1="{}" x2="{}" y2="{}""#,
            n(a.x),
            n(a.y),
            n(b.x),
            n(b.y)
        ),
        Geom::Polyline { pts, closed } => format!(
            r#"<{} points="{}""#,
            if *closed { "polygon" } else { "polyline" },
            points_str(pts)
        ),
        Geom::Rect { x, y, w, h, r } => {
            let (x, y, w, h) = norm_rect(*x, *y, *w, *h);
            let r = clamp_radius(*r, w, h);
            let mut s = format!(
                r#"<rect x="{}" y="{}" width="{}" height="{}""#,
                n(x),
                n(y),
                n(w),
                n(h)
            );
            if r > 0.0 {
                let _ = write!(s, r#" rx="{}""#, n(r));
            }
            s
        }
        Geom::Circle { c, r } => format!(r#"<circle cx="{}" cy="{}" r="{}""#, n(c.x), n(c.y), n(*r)),
        Geom::Arc { c, r, start, end } => {
            let (s, e) = normalized_sweep(*start, *end);
            if e - s >= 359.999 {
                return Some(format!(
                    r#"<circle cx="{}" cy="{}" r="{}""#,
                    n(c.x),
                    n(c.y),
                    n(*r)
                ));
            }
            if e - s <= 0.0 {
                return None;
            }
            let (ss, sc) = s.to_radians().sin_cos();
            let (es, ec) = e.to_radians().sin_cos();
            let large = if e - s > 180.0 { 1 } else { 0 };
            format!(
                r#"<path d="M{} {} A{} {} 0 {} 1 {} {}""#,
                n(c.x + r * sc),
                n(c.y + r * ss),
                n(*r),
                n(*r),
                large,
                n(c.x + r * ec),
                n(c.y + r * es)
            )
        }
    })
}


/// 切り抜き 1 つ分（型 × その後に掛かった変換）の `<mask>` を書く。
fn write_mask(out: &mut String, ev: &Evaluation, id: &str, cr: &CutRef) {
    let Some(cut) = ev.cuts.get(cr.cut) else { return };
    let (w, h) = (ev.width, ev.height);
    let _ = writeln!(
        out,
        r#"    <mask id="{id}" maskUnits="userSpaceOnUse" x="{}" y="{}" width="{}" height="{}">"#,
        n(-w),
        n(-h),
        n(3.0 * w),
        n(3.0 * h)
    );
    let ink = match cut.op {
        BoolOp::Subtract => {
            let _ = writeln!(
                out,
                r#"      <rect x="{}" y="{}" width="{}" height="{}" fill="white" stroke="none"/>"#,
                n(-w),
                n(-h),
                n(3.0 * w),
                n(3.0 * h)
            );
            "black"
        }
        BoolOp::Intersect => "white",
    };
    for s in &cut.shapes {
        let Some(el) = element(&s.geom) else { continue };
        let st = crate::render::cut_style(s, cut.gap);
        let fill = if s.geom.is_closed() { ink } else { "none" };
        let stroke = if st.width > 0.0 {
            format!(
                r#" stroke="{ink}" stroke-width="{}" stroke-linecap="{}" stroke-linejoin="{}""#,
                n(st.width),
                st.cap.as_str(),
                st.join.as_str()
            )
        } else {
            r#" stroke="none""#.to_string()
        };
        let _ = writeln!(
            out,
            r#"      {el} fill="{fill}"{stroke}{}/>"#,
            transform_attr(&s.transform.then(cr.transform))
        );
    }
    out.push_str("    </mask>\n");
}
/// SVG 文字列を作る。作図補助線は含めない。
pub fn to_svg(ev: &Evaluation, title: &str) -> String {
    let base = &ev.default_style;
    let mut out = String::new();
    let _ = writeln!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" fill="{fill}" stroke="{stroke}" stroke-width="{sw}" stroke-linecap="{cap}" stroke-linejoin="{join}">"#,
        w = n(ev.width),
        h = n(ev.height),
        fill = paint_str(base.fill),
        stroke = paint_str(base.stroke),
        sw = n(base.width),
        cap = base.cap.as_str(),
        join = base.join.as_str(),
    );
    if (base.opacity - 1.0).abs() > 1e-9 {
        // 既定の不透明度は直後に挿入した属性で表す（ルートの svg 要素に付ける）
        let o = n(base.opacity);
        if let Some(pos) = out.rfind(">") {
            out.insert_str(pos, &format!(r#" fill-opacity="{o}" stroke-opacity="{o}""#));
        }
    }
    if !title.is_empty() {
        let esc = title
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let _ = writeln!(out, "  <title>{esc}</title>");
    }
    if let Some(bg) = ev.background {
        let _ = writeln!(
            out,
            r#"  <rect width="{}" height="{}" fill="{}" stroke="none"/>"#,
            n(ev.width),
            n(ev.height),
            paint_str(Paint::Rgba(bg))
        );
    }
    // 切り抜きの mask（型 × 変換ごとに 1 つ）
    let mut masks: Vec<CutRef> = Vec::new();
    for item in ev.scene.iter().filter(|it| !it.construction && !it.cutter) {
        for cr in &item.cuts {
            if !masks.contains(cr) {
                masks.push(*cr);
            }
        }
    }
    let mask_id = |cr: &CutRef| format!("vmon-cut-{}", masks.iter().position(|m| m == cr).unwrap_or(0));
    if !masks.is_empty() {
        out.push_str("  <defs>\n");
        for cr in &masks {
            write_mask(&mut out, ev, &mask_id(cr), cr);
        }
        out.push_str("  </defs>\n");
    }
    for item in &ev.scene {
        if item.construction || item.cutter {
            continue;
        }
        let Some(el) = element(&item.geom) else {
            continue;
        };
        // mask は変換の外側の <g> に付ける（mask の座標をキャンバス座標のままにするため）
        let open: String = item.cuts.iter().map(|cr| format!(r#"<g mask="url(#{})">"#, mask_id(cr))).collect();
        let close = "</g>".repeat(item.cuts.len());
        let _ = writeln!(
            out,
            "  {open}{el}{}{}/>{close}",
            style_attrs(&item.style, base),
            transform_attr(&item.transform)
        );
    }
    out.push_str("</svg>\n");
    out
}

/// スプライト用の `<symbol id="…">`。切り抜きの mask の id には `id` を前に付けて、ほかのアイコンと重ならないようにする。
pub fn to_symbol(ev: &Evaluation, title: &str, id: &str) -> String {
    let full = to_svg(ev, title).replace("vmon-cut-", &format!("{id}-cut-"));
    let mut lines = full.lines();
    let root = lines.next().unwrap_or_default();
    // ルートの属性のうち xmlns・width・height を除いたもの
    let attrs: String = root
        .trim_start_matches("<svg")
        .trim_end_matches('>')
        .split(r#"" "#)
        .map(|a| a.trim().trim_end_matches('"').to_string())
        .filter(|a| !a.is_empty() && !a.starts_with("xmlns=") && !a.starts_with("width=") && !a.starts_with("height="))
        .map(|a| format!(" {a}\""))
        .collect();
    let mut out = format!("  <symbol id=\"{id}\"{attrs}>\n");
    for l in lines {
        if l.trim() == "</svg>" {
            continue;
        }
        out.push_str("  ");
        out.push_str(l);
        out.push('\n');
    }
    out.push_str("  </symbol>\n");
    out
}

/// `<symbol>` を集めたスプライト SVG（`<use href="sprite.svg#名前"/>` で使う）。
pub fn sprite(symbols: &[String]) -> String {
    let mut out = String::from("<svg xmlns=\"http://www.w3.org/2000/svg\" style=\"display: none\">\n");
    for s in symbols {
        out.push_str(s);
    }
    out.push_str("</svg>\n");
    out
}
