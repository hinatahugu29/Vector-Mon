//! 拘束の判定。各拘束を「残差（0 なら満たしている）」で表す。
//! 新しい拘束は [`residuals`] に 1 つ分岐を足せば、判定とソルバーの両方に対応する。

use crate::eval::Ctx;
use crate::geom::{Geom, P, line_distance};
use crate::recipe::{CONSTRAINT_KINDS, Constraint};

/// 満たしているとみなす残差（アイコン座標の単位、角度は度）。
pub const TOLERANCE: f64 = 1e-3;

#[derive(Debug, Clone, PartialEq)]
pub enum ConstraintState {
    Satisfied,
    Violated,
    /// 判定できなかった（理由つき）。
    Unevaluated(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConstraintStatus {
    pub index: usize,
    pub state: ConstraintState,
    /// 残差の最大絶対値。
    pub residual: f64,
}

pub fn check_constraint(c: &Constraint, ctx: &mut Ctx) -> ConstraintStatus {
    match residuals(c, ctx) {
        Ok(r) => {
            let m = r.iter().fold(0.0_f64, |a, v| a.max(v.abs()));
            ConstraintStatus {
                index: 0,
                state: if m <= TOLERANCE {
                    ConstraintState::Satisfied
                } else {
                    ConstraintState::Violated
                },
                residual: m,
            }
        }
        Err(reason) => ConstraintStatus {
            index: 0,
            state: ConstraintState::Unevaluated(reason),
            residual: 0.0,
        },
    }
}

/// 参照（`id` / `id.点名` / `id.属性`）を分ける。
fn split_ref(r: &str) -> (&str, Option<&str>) {
    match r.split_once('.') {
        Some((id, rest)) => (id, Some(rest)),
        None => (r, None),
    }
}

fn arg<'a>(c: &'a Constraint, which: &str) -> Result<&'a str, String> {
    let v = if which == "a" { &c.a } else { &c.b };
    v.as_deref()
        .ok_or_else(|| format!("「{}」には {which} が必要です", c.kind))
}

fn geom_of(ctx: &mut Ctx, id: &str) -> Result<Geom, String> {
    // 角丸・トリム・閉じた円弧は、元の図形で拘束を判定する
    ctx.entity_by_id(id).map(|e| e.geom.base().clone())
}

fn point(ctx: &mut Ctx, r: &str) -> Result<P, String> {
    let (id, name) = split_ref(r);
    let g = geom_of(ctx, id)?;
    match name {
        Some(n) => g
            .point(n)
            .ok_or_else(|| format!("図形「{id}」に点「{n}」はありません")),
        None => match g {
            Geom::Circle { c, .. } | Geom::Arc { c, .. } => Ok(c),
            _ => Err(format!("「{r}」は点ではありません（例: {id}.p1）")),
        },
    }
}

fn line(ctx: &mut Ctx, r: &str) -> Result<(P, P), String> {
    let (id, name) = split_ref(r);
    let g = geom_of(ctx, id)?;
    if let Some(n) = name {
        // 折れ線の辺 `id.s0`（p0→p1）
        if let (Some(i), Geom::Polyline { pts, closed }) =
            (n.strip_prefix('s').and_then(|s| s.parse::<usize>().ok()), &g)
        {
            let len = pts.len();
            if i + 1 < len {
                return Ok((pts[i], pts[i + 1]));
            }
            if *closed && i + 1 == len {
                return Ok((pts[i], pts[0]));
            }
        }
        return Err(format!("「{r}」は線分ではありません"));
    }
    g.as_line()
        .ok_or_else(|| format!("「{r}」は線分ではありません（line、または polyline の辺 id.s0）"))
}

fn circle(ctx: &mut Ctx, r: &str) -> Result<(P, f64), String> {
    let (id, _) = split_ref(r);
    geom_of(ctx, id)?
        .as_circle()
        .ok_or_else(|| format!("「{r}」は円・円弧ではありません"))
}

fn scalar(ctx: &mut Ctx, r: &str) -> Result<f64, String> {
    let (id, name) = split_ref(r);
    match name {
        Some(n) => ctx.entity_scalar(id, n),
        None => {
            let g = geom_of(ctx, id)?;
            match g {
                Geom::Line { a, b } => Ok(a.dist(b)),
                Geom::Circle { r, .. } | Geom::Arc { r, .. } => Ok(r),
                _ => Err(format!(
                    "「{r}」の比べる寸法を指定してください（例: {id}.w）"
                )),
            }
        }
    }
}

fn value(c: &Constraint, ctx: &mut Ctx) -> Result<f64, String> {
    let v = c
        .value
        .as_ref()
        .ok_or_else(|| format!("「{}」には value が必要です", c.kind))?;
    ctx.eval_num(v, true).map_err(|m| format!("value: {m}"))
}

fn angle_of(a: P, b: P) -> f64 {
    (b.y - a.y).atan2(b.x - a.x).to_degrees()
}

/// 角度差を -180〜180 に。
fn wrap180(d: f64) -> f64 {
    let mut d = d % 360.0;
    if d > 180.0 {
        d -= 360.0;
    }
    if d < -180.0 {
        d += 360.0;
    }
    d
}

fn unit(a: P, b: P) -> Result<P, String> {
    let d = b.sub(a);
    let l = d.len();
    if l < 1e-9 {
        return Err("長さ 0 の線分です".into());
    }
    Ok(d.scale(1.0 / l))
}

fn is_line(ctx: &mut Ctx, r: &str) -> bool {
    line(ctx, r).is_ok()
}

/// 拘束の残差。判定できないときは理由を返す。
pub fn residuals(c: &Constraint, ctx: &mut Ctx) -> Result<Vec<f64>, String> {
    if !c.enabled {
        return Err("無効にしています（enabled: false）".into());
    }
    if !CONSTRAINT_KINDS.contains(&c.kind.as_str()) {
        return Err(format!(
            "未対応の拘束「{}」（判定できる種類: {}）",
            c.kind,
            CONSTRAINT_KINDS.join(", ")
        ));
    }
    match c.kind.as_str() {
        "horizontal" | "vertical" => {
            let (p1, p2) = if c.b.is_some() {
                (point(ctx, arg(c, "a")?)?, point(ctx, arg(c, "b")?)?)
            } else {
                line(ctx, arg(c, "a")?)?
            };
            Ok(vec![if c.kind == "horizontal" {
                p1.y - p2.y
            } else {
                p1.x - p2.x
            }])
        }
        "coincident" => {
            let a = point(ctx, arg(c, "a")?)?;
            let b = point(ctx, arg(c, "b")?)?;
            Ok(vec![a.x - b.x, a.y - b.y])
        }
        "concentric" => {
            let (a, _) = circle(ctx, arg(c, "a")?)?;
            let (b, _) = circle(ctx, arg(c, "b")?)?;
            Ok(vec![a.x - b.x, a.y - b.y])
        }
        "symmetric" => {
            let a = point(ctx, arg(c, "a")?)?;
            let b = point(ctx, arg(c, "b")?)?;
            let axis = c.axis.as_deref().unwrap_or("vertical");
            match axis {
                "vertical" | "x" => {
                    let at = match &c.at {
                        Some(n) => ctx.eval_num(n, true)?,
                        None => ctx.sym("cx")?,
                    };
                    Ok(vec![a.x + b.x - 2.0 * at, a.y - b.y])
                }
                "horizontal" | "y" => {
                    let at = match &c.at {
                        Some(n) => ctx.eval_num(n, true)?,
                        None => ctx.sym("cy")?,
                    };
                    Ok(vec![a.y + b.y - 2.0 * at, a.x - b.x])
                }
                _ => Err(format!("axis「{axis}」は vertical / horizontal のどちらかです")),
            }
        }
        "equal" => {
            let a = scalar(ctx, arg(c, "a")?)?;
            let b = scalar(ctx, arg(c, "b")?)?;
            Ok(vec![a - b])
        }
        "distance" => {
            let v = value(c, ctx)?;
            let a_ref = arg(c, "a")?;
            match c.b.as_deref() {
                None => {
                    // a が線分なら長さ
                    let (p1, p2) = line(ctx, a_ref)?;
                    Ok(vec![p1.dist(p2) - v])
                }
                Some(b_ref) => {
                    let a = point(ctx, a_ref)?;
                    if split_ref(b_ref).1.is_none() && is_line(ctx, b_ref) {
                        let (l1, l2) = line(ctx, b_ref)?;
                        Ok(vec![line_distance(l1, l2, a) - v])
                    } else {
                        let b = point(ctx, b_ref)?;
                        Ok(vec![a.dist(b) - v])
                    }
                }
            }
        }
        "angle" => {
            let v = value(c, ctx)?;
            let (a1, a2) = line(ctx, arg(c, "a")?)?;
            let base = match c.b.as_deref() {
                None => angle_of(a1, a2),
                Some(b) => {
                    let (b1, b2) = line(ctx, b)?;
                    angle_of(b1, b2) - angle_of(a1, a2)
                }
            };
            Ok(vec![wrap180(base - v)])
        }
        "parallel" | "perpendicular" => {
            let (a1, a2) = line(ctx, arg(c, "a")?)?;
            let (b1, b2) = line(ctx, arg(c, "b")?)?;
            let ua = unit(a1, a2)?;
            let ub = unit(b1, b2)?;
            Ok(vec![if c.kind == "parallel" {
                ua.cross(ub)
            } else {
                ua.dot(ub)
            }])
        }
        "tangent" => {
            let a_ref = arg(c, "a")?;
            let (bc, br) = circle(ctx, arg(c, "b")?)?;
            if is_line(ctx, a_ref) {
                let (l1, l2) = line(ctx, a_ref)?;
                Ok(vec![line_distance(l1, l2, bc) - br])
            } else {
                let (ac, ar) = circle(ctx, a_ref)?;
                let d = ac.dist(bc);
                let outer = d - (ar + br);
                let inner = d - (ar - br).abs();
                Ok(vec![if outer.abs() <= inner.abs() { outer } else { inner }])
            }
        }
        "point_on" => {
            let a = point(ctx, arg(c, "a")?)?;
            let b_ref = arg(c, "b")?;
            if is_line(ctx, b_ref) {
                let (l1, l2) = line(ctx, b_ref)?;
                Ok(vec![line_distance(l1, l2, a)])
            } else {
                let (cc, r) = circle(ctx, b_ref).map_err(|e| {
                    // 参照先がないときは、その知らせのまま
                    if e.contains("円・円弧ではありません") {
                        format!("「{b_ref}」には点を乗せられません（b に使えるのは line、折れ線・多角形の辺 id.s0、円・円弧だけです。矩形の辺などに合わせるときは \"@id.left\" のような式で書いてください）")
                    } else {
                        e
                    }
                })?;
                Ok(vec![a.dist(cc) - r])
            }
        }
        _ => Err(format!("未対応の拘束「{}」", c.kind)),
    }
}
