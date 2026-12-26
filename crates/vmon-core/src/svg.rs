//! SVG 書き出し。外部ソフトで扱いやすいよう、図形は rect / circle / line / polyline などの基本要素で出し、
//! モディファイアの複製は `transform` 属性で表す。

use std::fmt::Write as _;

use crate::eval::{Evaluation, Paint, ResolvedStyle};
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
    for item in &ev.scene {
        if item.construction {
            continue;
        }
        let Some(el) = element(&item.geom) else {
            continue;
        };
        let _ = writeln!(
            out,
            "  {el}{}{}/>",
            style_attrs(&item.style, base),
            transform_attr(&item.transform)
        );
    }
    out.push_str("</svg>\n");
    out
}
