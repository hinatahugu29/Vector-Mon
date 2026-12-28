//! レシピの評価: パラメータ → キャンバス → 図形（参照の依存順）→ モディファイア → 拘束の判定。
//!
//! 反復計算はしない。式で書いた関係は依存グラフを上から評価するだけで常に正しく決まる。
//! エラーは黙って 0 にせず、診断（[`Diagnostic`]）に残し、その図形は描かない。

use std::collections::{HashMap, HashSet};

use crate::constraints::{ConstraintStatus, check_constraint};
use crate::expr::{self, Env, ExprError};
use crate::geom::{Affine, ArcClose, Geom, P, Seg, closed_arc, normalized_sweep, p, polygon_points, rounded_polyline, rounded_polyline_each, trim_polyline};
use crate::recipe::{ENTITY_KINDS, Entity, MODIFIER_KINDS, Num, Recipe, Style};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diagnostic {
    pub level: Level,
    /// 場所（例: `entities.body.x`、`parameters.padding`）。
    pub place: String,
    pub message: String,
}

/// 色の指定。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paint {
    None,
    /// `currentColor`（プレビューや PNG では前景色に置き換える）。
    Current,
    Rgba([u8; 4]),
}

impl Paint {
    pub fn parse(s: &str) -> Result<Paint, String> {
        let t = s.trim();
        match t.to_ascii_lowercase().as_str() {
            "none" | "transparent" => return Ok(Paint::None),
            "currentcolor" => return Ok(Paint::Current),
            "black" => return Ok(Paint::Rgba([0, 0, 0, 255])),
            "white" => return Ok(Paint::Rgba([255, 255, 255, 255])),
            _ => {}
        }
        parse_hex(t)
            .map(Paint::Rgba)
            .ok_or_else(|| format!("色「{t}」を読めません（#rrggbb / currentColor / none）"))
    }
    pub fn resolve(&self, fg: [u8; 4]) -> Option<[u8; 4]> {
        match self {
            Paint::None => None,
            Paint::Current => Some(fg),
            Paint::Rgba(c) => Some(*c),
        }
    }
}

pub fn parse_hex(s: &str) -> Option<[u8; 4]> {
    let h = s.strip_prefix('#')?;
    let digits: Vec<u8> = h
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<Vec<u8>>>()?;
    match digits.len() {
        3 => Some([digits[0] * 17, digits[1] * 17, digits[2] * 17, 255]),
        6 | 8 => {
            let b = |i: usize| digits[i] * 16 + digits[i + 1];
            Some([b(0), b(2), b(4), if digits.len() == 8 { b(6) } else { 255 }])
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cap {
    Butt,
    Round,
    Square,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}

impl Cap {
    pub fn as_str(self) -> &'static str {
        match self {
            Cap::Butt => "butt",
            Cap::Round => "round",
            Cap::Square => "square",
        }
    }
}
impl Join {
    pub fn as_str(self) -> &'static str {
        match self {
            Join::Miter => "miter",
            Join::Round => "round",
            Join::Bevel => "bevel",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedStyle {
    pub stroke: Paint,
    pub fill: Paint,
    pub width: f64,
    pub cap: Cap,
    pub join: Join,
    /// 不透明度 0〜1（線と塗りの両方）。
    pub opacity: f64,
}

impl Default for ResolvedStyle {
    fn default() -> Self {
        Self {
            stroke: Paint::Current,
            fill: Paint::None,
            width: 2.0,
            cap: Cap::Round,
            join: Join::Round,
            opacity: 1.0,
        }
    }
}

/// 評価済みの図形。
#[derive(Debug, Clone, PartialEq)]
pub struct EntityEval {
    /// 寸法の項目ごとの評価値（`field_keys` の順）。
    pub values: Vec<(String, f64)>,
    pub geom: Geom,
    pub style: ResolvedStyle,
}

impl EntityEval {
    pub fn value(&self, key: &str) -> Option<f64> {
        self.values.iter().find(|(k, _)| k == key).map(|(_, v)| *v)
    }
}

/// 描画単位（元の図形、またはモディファイアが作った変換付きの複製）。
#[derive(Debug, Clone, PartialEq)]
pub struct SceneItem {
    pub entity: usize,
    pub geom: Geom,
    pub transform: Affine,
    pub style: ResolvedStyle,
    pub construction: bool,
    /// モディファイアが作った複製なら true（キャンバス上では直接は編集しない）。
    pub copy: bool,
    /// 掛かっている切り抜き（subtract / intersect）。
    pub cuts: Vec<CutRef>,
    /// 描かない描画単位なら true（切り抜きの型、または keep: false の広げた形の元）。
    pub cutter: bool,
    /// 広げた形（offset）なら、合わせた元の図形すべて。後のモディファイアは、これがすべて対象のときだけこの形にも掛かる。
    pub sources: Vec<usize>,
}

impl SceneItem {
    /// モディファイアの対象の図形の集まりに、この描画単位が入るか。
    pub fn targeted_by(&self, targets: &HashSet<usize>) -> bool {
        targets.contains(&self.entity) && self.sources.iter().all(|s| targets.contains(s))
    }
}

/// 切り抜きの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoolOp {
    /// 型の範囲を取り除く。
    Subtract,
    /// 型の範囲だけを残す。
    Intersect,
}

/// 型（カッター）を構成する 1 つの図形。
#[derive(Debug, Clone)]
pub struct CutShape {
    pub geom: Geom,
    pub transform: Affine,
    pub style: ResolvedStyle,
}

/// subtract / intersect モディファイア 1 つ分の切り抜き。
#[derive(Debug, Clone)]
pub struct Cut {
    pub op: BoolOp,
    pub shapes: Vec<CutShape>,
    /// 型の範囲を外側へ広げる量。
    pub gap: f64,
    /// 元のモディファイアの番号。
    pub modifier: usize,
}

/// 図形に掛かる切り抜きの参照。`transform` は切り抜きの後で図形に掛かった変換（ミラーなど）で、
/// 型にも同じだけ掛ける（ミラーした図形には、ミラーした型が当たる）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CutRef {
    pub cut: usize,
    pub transform: Affine,
}

#[derive(Debug, Clone)]
pub struct Evaluation {
    pub width: f64,
    pub height: f64,
    pub padding: f64,
    pub background: Option<[u8; 4]>,
    pub default_style: ResolvedStyle,
    pub params: Vec<(String, Result<f64, String>)>,
    pub entities: Vec<Result<EntityEval, String>>,
    pub scene: Vec<SceneItem>,
    /// 切り抜き（SceneItem::cuts から参照される）。
    pub cuts: Vec<Cut>,
    pub constraints: Vec<ConstraintStatus>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Evaluation {
    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.level == Level::Error)
            .count()
    }
    pub fn param(&self, name: &str) -> Option<f64> {
        self.params
            .iter()
            .find(|(n, _)| n == name)
            .and_then(|(_, v)| v.as_ref().ok().copied())
    }
}

enum SymState {
    InProgress,
    Done(Result<f64, String>),
}
enum EntState {
    NotYet,
    InProgress,
    Done(Result<EntityEval, String>),
}

/// 組み込み変数（キャンバス由来）。
pub const BUILTINS: &[(&str, &str)] = &[
    ("width", "キャンバスの幅"),
    ("height", "キャンバスの高さ"),
    ("cx", "キャンバスの中心 x"),
    ("cy", "キャンバスの中心 y"),
    ("pad", "キャンバスの余白（canvas.padding）"),
];

/// 参照（`$名前`・`@図形.項目`）をたどる深さの上限。深すぎるとスタックがあふれて、エラーにもできずに落ちる。
const MAX_DEPTH: usize = 100;
/// 複製を含む描画要素の上限（1 つの図形を 360 個並べるのは余裕、配列の重ねすぎは止める）。
const MAX_SCENE: usize = 2000;
/// 式と数値の上限。桁外れの値は、計算や描画が終わらなかったり落ちたりする。
const MAX_VALUE: f64 = 1_000_000.0;
/// 線幅の上限（キャンバスの上限 4096 より十分大きい値。桁外れの太さは描画が止まる）。
const MAX_WIDTH: f64 = 10_000.0;

/// 評価中の状態。拘束の判定からも使う。
pub struct Ctx<'r> {
    pub recipe: &'r Recipe,
    syms: HashMap<String, SymState>,
    ents: Vec<EntState>,
    ids: HashMap<&'r str, usize>,
    depth: usize,
}

struct EnvAdapter<'a, 'r> {
    ctx: &'a mut Ctx<'r>,
    allow_refs: bool,
}

impl Env for EnvAdapter<'_, '_> {
    fn var(&mut self, name: &str) -> Result<f64, ExprError> {
        self.ctx.sym(name).map_err(ExprError)
    }
    fn reference(&mut self, id: &str, prop: &str) -> Result<f64, ExprError> {
        if !self.allow_refs {
            return Err(ExprError(format!(
                "ここでは図形の参照（@{id}.{prop}）は使えません"
            )));
        }
        self.ctx.entity_scalar(id, prop).map_err(ExprError)
    }
}

impl<'r> Ctx<'r> {
    pub fn new(recipe: &'r Recipe) -> Self {
        let mut ids = HashMap::new();
        for (i, e) in recipe.entities.iter().enumerate() {
            ids.entry(e.id.as_str()).or_insert(i);
        }
        Self {
            recipe,
            syms: HashMap::new(),
            ents: recipe.entities.iter().map(|_| EntState::NotYet).collect(),
            ids,
            depth: 0,
        }
    }

    pub fn eval_num(&mut self, num: &Num, allow_refs: bool) -> Result<f64, String> {
        if self.depth >= MAX_DEPTH {
            return Err(format!("参照が深すぎます（たどれるのは {MAX_DEPTH} 段まで）"));
        }
        self.depth += 1;
        let r = self.eval_num_inner(num, allow_refs);
        self.depth -= 1;
        match r {
            Ok(v) if v.abs() > MAX_VALUE => Err(format!("値が大きすぎます（-{MAX_VALUE}〜{MAX_VALUE} にしてください）")),
            r => r,
        }
    }

    fn eval_num_inner(&mut self, num: &Num, allow_refs: bool) -> Result<f64, String> {
        match num {
            Num::Lit(v) => {
                if v.is_finite() {
                    Ok(*v)
                } else {
                    Err("数値が有限ではありません".into())
                }
            }
            Num::Expr(s) => {
                let ast = expr::parse(s).map_err(|e| e.0)?;
                let mut env = EnvAdapter {
                    ctx: self,
                    allow_refs,
                };
                expr::eval(&ast, &mut env).map_err(|e| e.0)
            }
        }
    }

    /// `$name` を解決する（パラメータ → 組み込み変数の順）。
    pub fn sym(&mut self, name: &str) -> Result<f64, String> {
        match self.syms.get(name) {
            Some(SymState::Done(v)) => return v.clone(),
            Some(SymState::InProgress) => {
                return Err(format!("「${name}」が循環参照しています"));
            }
            None => {}
        }
        self.syms.insert(name.to_string(), SymState::InProgress);
        let recipe = self.recipe;
        let result = if let Some(param) = recipe.parameters.get(name) {
            self.eval_num(&param.value, false)
                .map_err(|e| format!("${name}: {e}"))
        } else {
            match name {
                "width" => self.eval_num(&recipe.canvas.width, false),
                "height" => self.eval_num(&recipe.canvas.height, false),
                "cx" => self.sym("width").map(|w| w / 2.0),
                "cy" => self.sym("height").map(|h| h / 2.0),
                "pad" => self.eval_num(&recipe.canvas.padding, false),
                _ => {
                    let names: Vec<String> = recipe
                        .parameters
                        .0
                        .iter()
                        .map(|p| format!("${}", p.name))
                        .collect();
                    Err(format!(
                        "パラメータ「${name}」はありません（あるもの: {}）",
                        if names.is_empty() {
                            "なし".into()
                        } else {
                            names.join(", ")
                        }
                    ))
                }
            }
        };
        self.syms
            .insert(name.to_string(), SymState::Done(result.clone()));
        result
    }

    pub fn entity_index(&self, id: &str) -> Option<usize> {
        self.ids.get(id).copied()
    }

    /// 図形を評価する（参照先があれば先に評価される）。
    pub fn entity(&mut self, i: usize) -> Result<EntityEval, String> {
        match &self.ents[i] {
            EntState::Done(r) => return r.clone(),
            EntState::InProgress => {
                return Err(format!(
                    "図形「{}」の参照が循環しています",
                    self.recipe.entities[i].id
                ));
            }
            EntState::NotYet => {}
        }
        self.ents[i] = EntState::InProgress;
        let recipe = self.recipe;
        let r = self.build_entity(&recipe.entities[i]);
        self.ents[i] = EntState::Done(r.clone());
        r
    }

    pub fn entity_by_id(&mut self, id: &str) -> Result<EntityEval, String> {
        let i = self
            .entity_index(id)
            .ok_or_else(|| format!("図形「{id}」はありません"))?;
        self.entity(i)
    }

    /// `@id.prop` を解決する。prop は寸法の項目、派生値（length など）、または `点名.x`。
    pub fn entity_scalar(&mut self, id: &str, prop: &str) -> Result<f64, String> {
        let ev = self.entity_by_id(id)?;
        if let Some((pt, axis)) = prop.rsplit_once('.')
            && !prop.starts_with("points.")
        {
            let q = ev
                .geom
                .point(pt)
                .ok_or_else(|| format!("図形「{id}」に点「{pt}」はありません"))?;
            return match axis {
                "x" => Ok(q.x),
                "y" => Ok(q.y),
                _ => Err(format!("「{prop}」の最後は .x か .y にしてください")),
            };
        }
        if let Some(v) = ev.value(prop) {
            return Ok(v);
        }
        ev.geom
            .derived_scalar(prop)
            .ok_or_else(|| format!("図形「{id}」に属性「{prop}」はありません"))
    }

    fn field(&mut self, e: &Entity, key: &str, default: Option<f64>) -> Result<f64, String> {
        match e.field(key) {
            Some(n) => self.eval_num(n, true).map_err(|m| format!("{key}: {m}")),
            None => default.ok_or_else(|| format!("{key} がありません")),
        }
    }

    /// トリムの範囲（書かれていなければ 0〜1）。値は `values` に足す。
    fn optional_fields(&mut self, e: &Entity, values: &mut Vec<(String, f64)>) -> Result<(), String> {
        for (k, _, _) in Entity::optional_schema(&e.kind) {
            if e.field(k).is_some() {
                let v = self.field(e, k, None)?;
                values.push((k.to_string(), v));
            }
        }
        Ok(())
    }
}

/// 書かれた値、なければ既定値。
fn opt(values: &[(String, f64)], k: &str, default: f64) -> f64 {
    values.iter().find(|(n, _)| n == k).map_or(default, |(_, v)| *v)
}

/// トリムの範囲（書かれていなければ 0〜1）。
fn trim(values: &[(String, f64)]) -> Result<(f64, f64), String> {
        let t0 = opt(values, "trim_start", 0.0);
        let t1 = opt(values, "trim_end", 1.0);
        if !(0.0..=1.0).contains(&t0) || !(0.0..=1.0).contains(&t1) {
            return Err("trim_start, trim_end は 0〜1 です".into());
        }
        if t0 >= t1 {
            return Err("trim_start は trim_end より小さくしてください".into());
        }
        Ok((t0, t1))
    }

/// 閉じた形・パスのトリム: 輪郭をたどる線（[`crate::geom::trim_track`]）の、長さの割合 t0〜t1 の部分だけを描く（折れ線になる）。
fn apply_trim(geom: Geom, values: &[(String, f64)]) -> Result<Geom, String> {
    let (t0, t1) = trim(values)?;
    if t0 <= 0.0 && t1 >= 1.0 {
        return Ok(geom);
    }
    let track = crate::geom::trim_track(&geom).ok_or("トリムは、部分パスが 1 つのパスにだけ使えます")?;
    let pts = trim_polyline(&track, t0, t1);
    if pts.len() < 2 {
        return Err("トリムの範囲が短すぎます".into());
    }
    Ok(Geom::Path { start: pts[0], segs: pts[1..].iter().map(|q| Seg::Line(*q)).collect(), closed: false, base: Box::new(geom) })
}

impl Ctx<'_> {

    fn build_entity(&mut self, e: &Entity) -> Result<EntityEval, String> {
        let mut values = Vec::new();
        let kind = e.kind.as_str();
        if !ENTITY_KINDS.contains(&kind) {
            return Err(format!(
                "未対応の図形の種類「{kind}」（使える種類: {}）",
                ENTITY_KINDS.join(", ")
            ));
        }
        let geom = if kind == "path" {
            let g = self.build_path(e, &mut values)?;
            self.optional_fields(e, &mut values)?;
            g
        } else if kind == "polyline" {
            let pts = e.points.as_deref().unwrap_or(&[]);
            if pts.len() < 2 {
                return Err("points は 2 点以上必要です".into());
            }
            let mut out = Vec::with_capacity(pts.len());
            for (i, pt) in pts.iter().enumerate() {
                let x = self
                    .eval_num(&pt[0], true)
                    .map_err(|m| format!("points[{i}].x: {m}"))?;
                let y = self
                    .eval_num(&pt[1], true)
                    .map_err(|m| format!("points[{i}].y: {m}"))?;
                values.push((format!("points.{i}.x"), x));
                values.push((format!("points.{i}.y"), y));
                out.push(p(x, y));
            }
            self.optional_fields(e, &mut values)?;
            let round = opt(&values, "round", 0.0);
            let mut radii = vec![round; out.len()];
            if let Some(rs) = &e.rounds {
                for (i, n) in rs.iter().enumerate().take(out.len()) {
                    let v = self.eval_num(n, true).map_err(|m| format!("rounds[{i}]: {m}"))?;
                    if v < 0.0 {
                        return Err(format!("rounds[{i}] が負の数です"));
                    }
                    values.push((format!("rounds.{i}"), v));
                    radii[i] = v;
                }
            }
            let (t0, t1) = trim(&values)?;
            let base = Geom::Polyline { pts: out.clone(), closed: e.closed };
            let trimmed = !e.closed && (t0 > 0.0 || t1 < 1.0);
            let pts = if trimmed { trim_polyline(&out, t0, t1) } else { out };
            // トリムすると角の番号がずれるので、角ごとの値はトリムしないときだけ使う
            let radii = if trimmed { vec![round; pts.len()] } else { radii };
            if radii.iter().any(|r| *r > 0.0) && pts.len() >= 3 {
                let (start, segs) = rounded_polyline_each(&pts, e.closed, &radii);
                Geom::Path { start, segs, closed: e.closed, base: Box::new(base) }
            } else if trimmed {
                Geom::Path { start: pts[0], segs: pts[1..].iter().map(|q| Seg::Line(*q)).collect(), closed: false, base: Box::new(base) }
            } else {
                base
            }
        } else {
            for (key, default) in Entity::scalar_schema(kind) {
                let v = self.field(e, key, *default)?;
                values.push((key.to_string(), v));
            }
            self.optional_fields(e, &mut values)?;
            let g = |k: &str| values.iter().find(|(n, _)| n == k).map_or(0.0, |(_, v)| *v);
            match kind {
                "line" => {
                    let (a, b) = (p(g("x1"), g("y1")), p(g("x2"), g("y2")));
                    let (t0, t1) = trim(&values)?;
                    let base = Geom::Line { a, b };
                    if t0 > 0.0 || t1 < 1.0 {
                        let at = |t: f64| a.add(b.sub(a).scale(t));
                        Geom::Path { start: at(t0), segs: vec![Seg::Line(at(t1))], closed: false, base: Box::new(base) }
                    } else {
                        base
                    }
                }
                "ellipse" => {
                    if g("rx") < 0.0 || g("ry") < 0.0 {
                        return Err("rx, ry は 0 以上です".into());
                    }
                    let (c, rx, ry) = (p(g("cx"), g("cy")), g("rx"), g("ry"));
                    let base = Geom::Ellipse { c, rx, ry };
                    if e.start.is_none() && e.end.is_none() {
                        base
                    } else {
                        // 楕円の円弧: 角度は中心から見た向き（右が 0、時計回りが正）。細かい折れ線で表し、元の楕円を base に持つ
                        let close = match e.close.as_deref() {
                            None | Some("open") => ArcClose::Open,
                            Some("chord") => ArcClose::Chord,
                            Some("pie") => ArcClose::Pie,
                            Some(o) => return Err(format!("close「{o}」は使えません（open / chord / pie）")),
                        };
                        let (s, en) = normalized_sweep(opt(&values, "start", 0.0), opt(&values, "end", 360.0));
                        let at = |deg: f64| {
                            let a = deg.to_radians();
                            // 向き a の半直線と楕円の交点
                            let k = 1.0 / ((a.cos() / rx.max(1e-12)).powi(2) + (a.sin() / ry.max(1e-12)).powi(2)).sqrt();
                            p(c.x + k * a.cos(), c.y + k * a.sin())
                        };
                        let n = (((en - s) / 3.0).ceil() as usize).max(2);
                        let mut segs: Vec<Seg> = (1..=n).map(|i| Seg::Line(at(s + (en - s) * i as f64 / n as f64))).collect();
                        let full = en - s >= 359.999;
                        if close == ArcClose::Pie && !full {
                            segs.push(Seg::Line(c));
                        }
                        Geom::Path { start: at(s), segs, closed: full || close != ArcClose::Open, base: Box::new(base) }
                    }
                }
                "polygon" => {
                    let n = g("sides").round();
                    if !(3.0..=64.0).contains(&n) {
                        return Err("sides は 3〜64 です".into());
                    }
                    if g("r") < 0.0 {
                        return Err("r が負の数です".into());
                    }
                    let inner = e.inner.as_ref().map(|_| opt(&values, "inner", 0.0));
                    let round = opt(&values, "round", 0.0);
                    let c = p(g("cx"), g("cy"));
                    let pts = polygon_points(c, g("r"), n as usize, g("rotation"), inner);
                    let base = Geom::Polyline { pts: pts.clone(), closed: true };
                    if round > 0.0 {
                        let (start, segs) = rounded_polyline(&pts, true, round);
                        Geom::Path { start, segs, closed: true, base: Box::new(base) }
                    } else {
                        base
                    }
                }
                "rect" => Geom::Rect {
                    x: g("x"),
                    y: g("y"),
                    w: g("w"),
                    h: g("h"),
                    r: g("r"),
                },
                "circle" => {
                    if g("r") < 0.0 {
                        return Err("r が負の数です".into());
                    }
                    Geom::Circle {
                        c: p(g("cx"), g("cy")),
                        r: g("r"),
                    }
                }
                _ => {
                    if g("r") < 0.0 {
                        return Err("r が負の数です".into());
                    }
                    let (c, r) = (p(g("cx"), g("cy")), g("r"));
                    let base = Geom::Arc { c, r, start: g("start"), end: g("end") };
                    let close = match e.close.as_deref() {
                        None | Some("open") => ArcClose::Open,
                        Some("chord") => ArcClose::Chord,
                        Some("pie") => ArcClose::Pie,
                        Some(o) => return Err(format!("close「{o}」は使えません（open / chord / pie）")),
                    };
                    let (t0, t1) = trim(&values)?;
                    let (s, en) = normalized_sweep(g("start"), g("end"));
                    let (s, en) = (s + (en - s) * t0, s + (en - s) * t1);
                    if close == ArcClose::Open && t0 <= 0.0 && t1 >= 1.0 {
                        base
                    } else {
                        let (start, segs, closed) = closed_arc(c, r, s, en, close);
                        Geom::Path { start, segs, closed, base: Box::new(base) }
                    }
                }
            }
        };
        // 閉じた形・パスのトリム（直線・円弧・開いた折れ線は上でそれぞれ扱う）
        let geom = if matches!(kind, "rect" | "circle" | "ellipse" | "polygon" | "path") || (kind == "polyline" && e.closed) {
            apply_trim(geom, &values)?
        } else {
            geom
        };
        let base = self.recipe.style.clone();
        let style = self.resolve_style(&base, &e.style)?;
        Ok(EntityEval {
            values,
            geom,
            style,
        })
    }

    /// パス: 部分パスごとに節点をつなぐ。どちらかの節点に取っ手があれば 3 次ベジェ曲線、なければ直線。
    fn build_path(&mut self, e: &Entity, values: &mut Vec<(String, f64)>) -> Result<Geom, String> {
        let sps = e.paths.as_deref().unwrap_or(&[]);
        if sps.is_empty() {
            return Err("paths がありません（部分パスを 1 つ以上書いてください）".into());
        }
        let mut start = None;
        let mut segs = Vec::new();
        let mut all = Vec::new();
        for (si, sp) in sps.iter().enumerate() {
            if sp.nodes.len() < 2 {
                return Err(format!("paths[{si}] は節点が 2 つ以上必要です"));
            }
            let mut nodes = Vec::with_capacity(sp.nodes.len());
            for (ni, node) in sp.nodes.iter().enumerate() {
                let mut get = |k: &str| -> Result<Option<f64>, String> {
                    match node.get(k) {
                        Some(n) => {
                            let v = self.eval_num(n, true).map_err(|m| format!("paths[{si}][{ni}].{k}: {m}"))?;
                            values.push((format!("paths.{si}.{ni}.{k}"), v));
                            Ok(Some(v))
                        }
                        None => Ok(None),
                    }
                };
                let pos = p(get("x")?.unwrap_or(0.0), get("y")?.unwrap_or(0.0));
                let pair = |a: Option<f64>, b: Option<f64>, name: &str| match (a, b) {
                    (Some(x), Some(y)) => Ok(Some(p(x, y))),
                    (None, None) => Ok(None),
                    _ => Err(format!("paths[{si}][{ni}]: {name} は x と y を組で書いてください")),
                };
                let hin = pair(get("ix")?, get("iy")?, "ix, iy")?;
                let hout = pair(get("ox")?, get("oy")?, "ox, oy")?;
                nodes.push((pos, hin, hout));
                all.push(pos);
            }
            let first = nodes[0].0;
            match start {
                None => start = Some(first),
                Some(_) => segs.push(Seg::Move(first)),
            }
            crate::geom::bezier_segs(&nodes, sp.closed, &mut segs);
        }
        let base = Geom::Polyline { pts: all, closed: sps.len() == 1 && sps[0].closed };
        Ok(Geom::Path { start: start.unwrap_or_default(), segs, closed: false, base: Box::new(base) })
    }

    pub fn resolve_style(&mut self, base: &Style, over: &Style) -> Result<ResolvedStyle, String> {
        let mut s = ResolvedStyle::default();
        let pick = |a: &Option<String>, b: &Option<String>| b.clone().or_else(|| a.clone());
        if let Some(c) = pick(&base.stroke, &over.stroke) {
            s.stroke = parse_named_paint(self.recipe, &c).map_err(|m| format!("stroke: {m}"))?;
        }
        if let Some(c) = pick(&base.fill, &over.fill) {
            s.fill = parse_named_paint(self.recipe, &c).map_err(|m| format!("fill: {m}"))?;
        }
        if let Some(n) = over.stroke_width.as_ref().or(base.stroke_width.as_ref()) {
            s.width = self
                .eval_num(n, true)
                .map_err(|m| format!("stroke_width: {m}"))?;
            if s.width < 0.0 {
                return Err("stroke_width が負の数です".into());
            }
            if s.width > MAX_WIDTH {
                return Err(format!("stroke_width は {MAX_WIDTH} 以下にしてください"));
            }
        }
        if let Some(n) = over.opacity.as_ref().or(base.opacity.as_ref()) {
            let o = self.eval_num(n, true).map_err(|m| format!("opacity: {m}"))?;
            if !(0.0..=1.0).contains(&o) {
                return Err(format!("opacity は 0〜1 です（{}）", crate::recipe::fmt_num(o)));
            }
            s.opacity = o;
        }
        if let Some(c) = pick(&base.cap, &over.cap) {
            s.cap = match c.as_str() {
                "butt" => Cap::Butt,
                "round" => Cap::Round,
                "square" => Cap::Square,
                _ => return Err(format!("cap「{c}」は butt / round / square のどれかです")),
            };
        }
        if let Some(c) = pick(&base.join, &over.join) {
            s.join = match c.as_str() {
                "miter" => Join::Miter,
                "round" => Join::Round,
                "bevel" => Join::Bevel,
                _ => return Err(format!("join「{c}」は miter / round / bevel のどれかです")),
            };
        }
        Ok(s)
    }
}

/// レシピを評価する。
pub fn evaluate(recipe: &Recipe) -> Evaluation {
    let mut ctx = Ctx::new(recipe);
    let mut diags = Vec::new();
    let err = |place: String, message: String, diags: &mut Vec<Diagnostic>| {
        diags.push(Diagnostic {
            level: Level::Error,
            place,
            message,
        });
    };

    // パラメータ
    let mut params = Vec::new();
    let mut seen = HashSet::new();
    for prm in &recipe.parameters.0 {
        if !seen.insert(prm.name.as_str()) {
            diags.push(Diagnostic {
                level: Level::Warning,
                place: format!("parameters.{}", prm.name),
                message: "同じ名前のパラメータが複数あります（最初のものを使います）".into(),
            });
        }
        let v = ctx.sym(&prm.name);
        if let Err(m) = &v {
            err(format!("parameters.{}", prm.name), m.clone(), &mut diags);
        }
        params.push((prm.name.clone(), v));
    }

    // キャンバス
    let mut canvas_value = |key: &str, diags: &mut Vec<Diagnostic>, fallback: f64| match ctx.sym(key) {
        Ok(v) => v,
        Err(m) => {
            diags.push(Diagnostic {
                level: Level::Error,
                place: format!("canvas.{key}"),
                message: m,
            });
            fallback
        }
    };
    let mut width = canvas_value("width", &mut diags, 24.0);
    let mut height = canvas_value("height", &mut diags, 24.0);
    let padding = canvas_value("pad", &mut diags, 0.0);
    for (name, v) in [("width", &mut width), ("height", &mut height)] {
        if !(*v > 0.0 && *v <= 4096.0) {
            diags.push(Diagnostic {
                level: Level::Error,
                place: format!("canvas.{name}"),
                message: format!("{name} は 0 より大きく 4096 以下にしてください（24 として扱います）"),
            });
            *v = 24.0;
        }
    }
    for (name, v) in &recipe.colors {
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            err(format!("colors.{name}"), "色の名前は英数字と _ にしてください".into(), &mut diags);
        }
        if let Err(m) = parse_named_paint(recipe, &format!("${name}")) {
            err(format!("colors.{name}"), m, &mut diags);
        }
        let _ = v;
    }
    let background = match &recipe.canvas.background {
        None => None,
        Some(s) => match parse_named_paint(recipe, s) {
            Ok(Paint::Rgba(c)) => Some(c),
            Ok(_) => None,
            Err(m) => {
                err("canvas.background".into(), m, &mut diags);
                None
            }
        },
    };
    let default_style = ctx
        .resolve_style(&recipe.style, &Style::default())
        .unwrap_or_else(|m| {
            err("style".into(), m, &mut diags);
            ResolvedStyle::default()
        });

    // 図形
    let mut ids = HashSet::new();
    for e in &recipe.entities {
        if e.id.is_empty() {
            diags.push(Diagnostic {
                level: Level::Warning,
                place: "entities".into(),
                message: format!("id のない図形（{}）があります。参照できません", e.kind),
            });
        } else if !ids.insert(e.id.as_str()) {
            diags.push(Diagnostic {
                level: Level::Warning,
                place: format!("entities.{}", e.id),
                message: "同じ id の図形が複数あります（参照は最初のものを指します）".into(),
            });
        }
    }
    let mut entities = Vec::with_capacity(recipe.entities.len());
    for (i, e) in recipe.entities.iter().enumerate() {
        let r = ctx.entity(i);
        if let Err(m) = &r {
            err(format!("entities.{}", e.id), m.clone(), &mut diags);
        }
        entities.push(r);
    }

    // シーン
    let mut scene: Vec<SceneItem> = Vec::new();
    for (i, (e, r)) in recipe.entities.iter().zip(&entities).enumerate() {
        if let Ok(ev) = r
            && !e.hidden
        {
            scene.push(SceneItem {
                entity: i,
                geom: ev.geom.clone(),
                transform: Affine::IDENTITY,
                style: ev.style,
                construction: e.construction,
                copy: false,
                cuts: Vec::new(),
                cutter: false,
                sources: Vec::new(),
            });
        }
    }

    // モディファイア（変換付きの複製を足す。後のモディファイアは前の複製も対象にする）
    let mut cuts: Vec<Cut> = Vec::new();
    for (mi, m) in recipe.modifiers.iter().enumerate() {
        let place = format!("modifiers[{mi}]");
        if !MODIFIER_KINDS.contains(&m.kind.as_str()) {
            diags.push(Diagnostic {
                level: Level::Error,
                place,
                message: format!(
                    "未対応のモディファイア「{}」（使える種類: {}）。適用していません",
                    m.kind,
                    MODIFIER_KINDS.join(", ")
                ),
            });
            continue;
        }
        let mut targets = HashSet::new();
        for id in &m.entities {
            match ctx.entity_index(id) {
                Some(i) => {
                    targets.insert(i);
                }
                None => diags.push(Diagnostic {
                    level: Level::Error,
                    place: place.clone(),
                    message: format!("対象の図形「{id}」がありません"),
                }),
            }
        }
        let cutter_idx: Vec<Option<usize>> = m.cutters.iter().map(|id| ctx.entity_index(id)).collect();
        let mut num = |n: &Option<Num>, default: f64, key: &str, diags: &mut Vec<Diagnostic>| match n {
            None => default,
            Some(n) => match ctx.eval_num(n, true) {
                Ok(v) => v,
                Err(msg) => {
                    diags.push(Diagnostic {
                        level: Level::Error,
                        place: format!("{place}.{key}"),
                        message: msg,
                    });
                    default
                }
            },
        };
        if m.kind == "subtract" || m.kind == "intersect" {
            let op = if m.kind == "subtract" { BoolOp::Subtract } else { BoolOp::Intersect };
            let mut cutter_set = HashSet::new();
            for (id, ix) in m.cutters.iter().zip(&cutter_idx) {
                match *ix {
                    Some(i) => {
                        cutter_set.insert(i);
                    }
                    None => diags.push(Diagnostic {
                        level: Level::Error,
                        place: format!("{place}.cutters"),
                        message: format!("型の図形「{id}」がありません"),
                    }),
                }
            }
            if m.cutters.is_empty() {
                diags.push(Diagnostic {
                    level: Level::Error,
                    place: place.clone(),
                    message: format!("{} には cutters（型の図形）が要ります", m.kind),
                });
                continue;
            }
            // entities を書かなければ、型の図形（いちばん後のもの）より前に描く図形すべてを切る。
            // 補助線と型の図形（このモディファイアの型も、それまでの切り抜きの型も）は切らない。
            let before_all = m.entities.is_empty();
            if before_all {
                let last = cutter_set.iter().copied().max().unwrap_or(0);
                for (i, e) in recipe.entities.iter().enumerate().take(last) {
                    if !e.construction && !cutter_set.contains(&i) {
                        targets.insert(i);
                    }
                }
            }
            if let Some(i) = targets.iter().find(|i| cutter_set.contains(i)) {
                diags.push(Diagnostic {
                    level: Level::Error,
                    place: place.clone(),
                    message: format!("図形「{}」が entities と cutters の両方にあります。適用していません", recipe.entities[*i].id),
                });
                continue;
            }
            let mut gap = num(&m.gap, 0.0, "gap", &mut diags);
            if gap < 0.0 {
                diags.push(Diagnostic {
                    level: Level::Warning,
                    place: format!("{place}.gap"),
                    message: "gap は 0 以上です。0 として扱います".into(),
                });
                gap = 0.0;
            }
            if gap > MAX_WIDTH {
                diags.push(Diagnostic {
                    level: Level::Error,
                    place: format!("{place}.gap"),
                    message: format!("gap は {MAX_WIDTH} 以下にしてください（0 として扱います）"),
                });
                gap = 0.0;
            }
            let shapes: Vec<CutShape> = scene
                .iter()
                .filter(|it| cutter_set.contains(&it.entity))
                .map(|it| CutShape { geom: it.geom.clone(), transform: it.transform, style: it.style })
                .collect();
            if shapes.is_empty() {
                diags.push(Diagnostic {
                    level: Level::Warning,
                    place: place.clone(),
                    message: "型の図形が評価できないか非表示のため、切り抜きは何もしません".into(),
                });
            }
            let idx = cuts.len();
            cuts.push(Cut { op, shapes, gap, modifier: mi });
            let keep = m.keep.unwrap_or(false);
            let mut hit = 0;
            for it in scene.iter_mut() {
                if it.targeted_by(&targets) && !(before_all && it.cutter) {
                    hit += 1;
                    it.cuts.push(CutRef { cut: idx, transform: Affine::IDENTITY });
                }
                if !keep && cutter_set.contains(&it.entity) {
                    it.cutter = true;
                }
            }
            if before_all && hit == 0 && !cutter_set.is_empty() {
                diags.push(Diagnostic {
                    level: Level::Warning,
                    place: place.clone(),
                    message: "型の図形より前（下）に、切られる図形がありません（型の図形を後ろへ並べ替えるか、切られる図形を entities に書いてください）".into(),
                });
            }
            continue;
        }
        if m.kind == "offset" {
            // 広げた形: 対象の図形（とそれまでの複製）の描かれる範囲を合成して広げ、塗りの形として足す
            if m.entities.is_empty() {
                diags.push(Diagnostic { level: Level::Error, place: place.clone(), message: "offset には entities（広げる図形）が要ります".into() });
                continue;
            }
            let amount = num(&m.amount, 1.0, "amount", &mut diags);
            let round = match m.join.as_deref() {
                None | Some("round") => true,
                Some("miter") => false,
                Some(o) => {
                    diags.push(Diagnostic { level: Level::Error, place: format!("{place}.join"), message: format!("join「{o}」は round / miter のどちらかです。round として扱います") });
                    true
                }
            };
            let sources: Vec<&SceneItem> = scene.iter().filter(|it| it.targeted_by(&targets) && !it.construction && !it.cutter).collect();
            let mut source_ids: Vec<usize> = sources.iter().map(|it| it.entity).chain(sources.iter().flat_map(|it| it.sources.iter().copied())).collect();
            source_ids.sort_unstable();
            source_ids.dedup();
            let Some(first) = sources.first() else {
                diags.push(Diagnostic { level: Level::Warning, place: place.clone(), message: "広げる図形が評価できないか非表示のため、何もしません".into() });
                continue;
            };
            let (entity, style) = (first.entity, first.style);
            let (area, _) = crate::outline::area_of(sources, &cuts, crate::outline::DEFAULT_TOL);
            let shapes = crate::outline::offset_shapes(&area, amount, round);
            if !m.keep.unwrap_or(true) {
                for it in scene.iter_mut().filter(|it| it.targeted_by(&targets)) {
                    it.cutter = true;
                }
            }
            let Some(geom) = crate::outline::shapes_to_geom(&shapes) else {
                diags.push(Diagnostic { level: Level::Warning, place: place.clone(), message: "広げた形がなくなりました（内へ縮めすぎ）".into() });
                continue;
            };
            // 色は元の図形の塗り（なければ線）。元の図形の下に描く
            let paint = if style.fill != Paint::None { style.fill } else { style.stroke };
            let item = SceneItem {
                entity,
                geom,
                transform: Affine::IDENTITY,
                style: ResolvedStyle { fill: paint, stroke: Paint::None, width: 0.0, ..style },
                construction: false,
                copy: true,
                cuts: Vec::new(),
                cutter: false,
                sources: source_ids,
            };
            let at = scene.iter().position(|it| targets.contains(&it.entity)).unwrap_or(scene.len());
            scene.insert(at, item);
            continue;
        }
        let transforms: Vec<Affine> = if m.kind == "mirror" {
            let axis = m.axis.as_deref().unwrap_or("vertical");
            match axis {
                "vertical" | "x" => vec![Affine::mirror_x(num(&m.at, width / 2.0, "at", &mut diags))],
                "horizontal" | "y" => {
                    vec![Affine::mirror_y(num(&m.at, height / 2.0, "at", &mut diags))]
                }
                _ => {
                    diags.push(Diagnostic {
                        level: Level::Error,
                        place: place.clone(),
                        message: format!("axis「{axis}」は vertical / horizontal のどちらかです"),
                    });
                    vec![]
                }
            }
        } else {
            let count = num(&m.count, 1.0, "count", &mut diags).round();
            let count = if (1.0..=360.0).contains(&count) {
                count as usize
            } else {
                diags.push(Diagnostic {
                    level: Level::Error,
                    place: format!("{place}.count"),
                    message: "count は 1〜360 にしてください".into(),
                });
                1
            };
            if m.kind == "linear_array" {
                // 線形配列: 元から (dx, dy) ずつずらして count 個（元を含む）
                let dx = num(&m.dx, 0.0, "dx", &mut diags);
                let dy = num(&m.dy, 0.0, "dy", &mut diags);
                if count > 1 && dx == 0.0 && dy == 0.0 {
                    diags.push(Diagnostic {
                        level: Level::Warning,
                        place: place.clone(),
                        message: "dx も dy も 0 なので、複製が元と重なります".into(),
                    });
                }
                (1..count).map(|k| Affine::translate(dx * k as f64, dy * k as f64)).collect()
            } else {
                let step = num(&m.step, 360.0 / count as f64, "step", &mut diags);
                let c: P = p(
                    num(&m.cx, width / 2.0, "cx", &mut diags),
                    num(&m.cy, height / 2.0, "cy", &mut diags),
                );
                (1..count).map(|k| Affine::rotate_about(step * k as f64, c)).collect()
            }
        };
        let sources: Vec<SceneItem> = scene
            .iter()
            .filter(|it| it.targeted_by(&targets))
            .cloned()
            .collect();
        let total = scene.len() + sources.len() * transforms.len();
        if total > MAX_SCENE {
            diags.push(Diagnostic {
                level: Level::Error,
                place: place.clone(),
                message: format!("複製が多すぎるので、何もしません（全部で {total} 個になります。上限は {MAX_SCENE} 個）"),
            });
            continue;
        }
        for t in transforms {
            for s in &sources {
                scene.push(SceneItem {
                    transform: s.transform.then(t),
                    copy: true,
                    cuts: s
                        .cuts
                        .iter()
                        .map(|c| CutRef { cut: c.cut, transform: c.transform.then(t) })
                        .collect(),
                    ..s.clone()
                });
            }
        }
    }

    // 拘束
    let mut constraints = Vec::with_capacity(recipe.constraints.len());
    for (ci, c) in recipe.constraints.iter().enumerate() {
        let st = check_constraint(c, &mut ctx);
        constraints.push(ConstraintStatus { index: ci, ..st });
    }

    Evaluation {
        width,
        height,
        padding,
        background,
        default_style,
        params,
        entities,
        scene,
        cuts,
        constraints,
        diagnostics: diags,
    }
}

/// 色の指定を読む。`$名前` はレシピの `colors` から引く（名前付きの色の値に `$` は使えない）。
pub fn parse_named_paint(recipe: &Recipe, s: &str) -> Result<Paint, String> {
    let t = s.trim();
    if let Some(name) = t.strip_prefix('$') {
        let Some(v) = recipe.colors.get(name) else {
            let known: Vec<&str> = recipe.colors.keys().map(String::as_str).collect();
            return Err(if known.is_empty() {
                format!("色「${name}」がありません（colors に定義してください）")
            } else {
                format!("色「${name}」がありません（colors: {}）", known.join(", "))
            });
        };
        if v.trim().starts_with('$') {
            return Err(format!("colors.{name} に別の色の名前は使えません（#rrggbb などで書きます）"));
        }
        return Paint::parse(v).map_err(|m| format!("colors.{name}: {m}"));
    }
    Paint::parse(t)
}
