//! SVG の限定的な読み込み（レシピの下書きを作る）。
//!
//! 読めるもの: `line` `rect` `circle` `ellipse` `polyline` `polygon` `path`、`g` の入れ子、
//! 線・塗りの属性（属性と `style="…"` の両方）、移動と拡大縮小だけの `transform`。
//! `path` は直線だけの部分を折れ線に、円弧 1 本だけの部分を円弧にする。曲線（C/S/Q/T）や、
//! ほかの線につながった円弧のある部分はパス（`type: "path"`、3 次ベジェ曲線）にする（円弧は曲線に直す）。
//! そのうち傾いた楕円の円弧は折れ線で近似する。
//! 読めないもの（文字・画像・グラデーション・mask・clipPath・回転など）は飛ばし、`notes` に書く。

use std::collections::BTreeMap;

use crate::geom::{P, p as pt};
use crate::recipe::{Canvas, Entity, Num, Params, Recipe, Style};

/// 読み込みの結果。
pub struct Imported {
    pub recipe: Recipe,
    /// 飛ばしたもの・近似したもの（同じ内容はまとめて件数を付ける）。
    pub notes: Vec<String>,
}

// ---- 小さな XML の読み取り ----

#[derive(Debug)]
enum Tok {
    Open { name: String, attrs: BTreeMap<String, String>, empty: bool },
    Close(String),
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn tokenize(text: &str) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find('<') {
        rest = &rest[i..];
        if let Some(r) = rest.strip_prefix("<!--") {
            let end = r.find("-->").ok_or("コメントが閉じていません")?;
            rest = &r[end + 3..];
            continue;
        }
        if let Some(r) = rest.strip_prefix("<![CDATA[") {
            let end = r.find("]]>").ok_or("CDATA が閉じていません")?;
            rest = &r[end + 3..];
            continue;
        }
        if rest.starts_with("<?") || rest.starts_with("<!") {
            let end = rest.find('>').ok_or("宣言が閉じていません")?;
            rest = &rest[end + 1..];
            continue;
        }
        // 属性値の中の > を飛ばしながらタグの終わりを探す
        let bytes = rest.as_bytes();
        let mut q: Option<u8> = None;
        let mut end = None;
        for (k, &b) in bytes.iter().enumerate().skip(1) {
            match q {
                Some(c) if b == c => q = None,
                Some(_) => {}
                None if b == b'"' || b == b'\'' => q = Some(b),
                None if b == b'>' => {
                    end = Some(k);
                    break;
                }
                None => {}
            }
        }
        let end = end.ok_or("タグが閉じていません")?;
        let inner = &rest[1..end];
        rest = &rest[end + 1..];
        if let Some(name) = inner.strip_prefix('/') {
            out.push(Tok::Close(name.trim().to_string()));
            continue;
        }
        let empty = inner.ends_with('/');
        let inner = inner.trim_end_matches('/');
        let name_end = inner.find(|c: char| c.is_whitespace()).unwrap_or(inner.len());
        let name = inner[..name_end].to_string();
        let mut attrs = BTreeMap::new();
        let mut s = &inner[name_end..];
        loop {
            s = s.trim_start();
            let Some(eq) = s.find('=') else { break };
            let key = s[..eq].trim().to_string();
            let after = s[eq + 1..].trim_start();
            let Some(qc) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else { break };
            let Some(close) = after[1..].find(qc) else { break };
            attrs.insert(key, unescape(&after[1..1 + close]));
            s = &after[close + 2..];
        }
        out.push(Tok::Open { name, attrs, empty });
    }
    Ok(out)
}

// ---- スタイルと変換 ----

#[derive(Debug, Clone, Default, PartialEq)]
struct St {
    fill: Option<String>,
    stroke: Option<String>,
    width: Option<f64>,
    cap: Option<String>,
    join: Option<String>,
    /// `opacity`（親の分を掛け合わせたもの）。
    opacity: Option<f64>,
    /// `fill-opacity`・`stroke-opacity`（親から受け継ぎ、書けば置き換わる）。
    fill_opacity: Option<f64>,
    stroke_opacity: Option<f64>,
}

impl St {
    /// レシピの不透明度（線と塗りで 1 つ）にまとめる。2 つ目は、線と塗りで違うため片方を捨てたか。
    fn alpha(&self) -> (Option<f64>, bool) {
        if self.opacity.is_none() && self.fill_opacity.is_none() && self.stroke_opacity.is_none() {
            return (None, false);
        }
        let on = |c: &Option<String>| c.as_deref().is_some_and(|c| c != "none");
        let (f, s) = (self.fill_opacity.unwrap_or(1.0), self.stroke_opacity.unwrap_or(1.0));
        let (part, lost) = match (on(&self.fill), on(&self.stroke)) {
            (true, false) => (f, false),
            (false, _) => (s, false),
            (true, true) => (s, (f - s).abs() > 1e-9),
        };
        (Some(self.opacity.unwrap_or(1.0) * part), lost)
    }
}

/// 不透明度（0〜1 の数か、百分率）。
fn alpha_value(v: &str) -> Option<f64> {
    let o = *numbers(v).first()?;
    Some((if v.trim_end().ends_with('%') { o / 100.0 } else { o }).clamp(0.0, 1.0))
}

/// アフィン変換（x' = a·x + c·y + e、y' = b·x + d·y + f。SVG の matrix と同じ並び）。
#[derive(Debug, Clone, Copy)]
struct Tf {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Tf {
    const ID: Tf = Tf { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
    fn translate(x: f64, y: f64) -> Tf {
        Tf { e: x, f: y, ..Tf::ID }
    }
    fn ap(&self, q: P) -> P {
        pt(self.a * q.x + self.c * q.y + self.e, self.b * q.x + self.d * q.y + self.f)
    }
    /// self の内側に `i` を掛ける。
    fn then(&self, i: &Tf) -> Tf {
        Tf {
            a: self.a * i.a + self.c * i.b,
            b: self.b * i.a + self.d * i.b,
            c: self.a * i.c + self.c * i.d,
            d: self.b * i.c + self.d * i.d,
            e: self.a * i.e + self.c * i.f + self.e,
            f: self.b * i.e + self.d * i.f + self.f,
        }
    }
    /// 線幅などに掛ける倍率。
    fn scale(&self) -> f64 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }
    /// 回転＋一様な拡大（反転なし）なら (倍率, 回転角 度)。
    fn similarity(&self) -> Option<(f64, f64)> {
        let eps = 1e-9 * (self.a.abs() + self.b.abs()).max(1.0);
        ((self.a - self.d).abs() < eps && (self.b + self.c).abs() < eps && (self.a != 0.0 || self.b != 0.0))
            .then(|| (self.a.hypot(self.b), self.b.atan2(self.a).to_degrees()))
    }
    /// 回転・傾きがない（軸に沿った拡大と移動だけ）なら (x 倍率, y 倍率)。
    fn axis(&self) -> Option<(f64, f64)> {
        (self.b.abs() < 1e-9 && self.c.abs() < 1e-9).then_some((self.a, self.d))
    }
}

fn numbers(s: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_digit() || c == b'-' || c == b'+' || c == b'.' {
            let start = i;
            i += 1;
            let mut dot = c == b'.';
            let mut exp = false;
            while i < b.len() {
                let d = b[i];
                if d.is_ascii_digit() {
                    i += 1;
                } else if d == b'.' && !dot && !exp {
                    dot = true;
                    i += 1;
                } else if (d == b'e' || d == b'E') && !exp {
                    exp = true;
                    i += 1;
                    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
                        i += 1;
                    }
                } else {
                    break;
                }
            }
            if let Ok(v) = s[start..i].parse() {
                out.push(v);
            }
        } else {
            i += 1;
        }
    }
    out
}

fn parse_transform(s: &str) -> Result<Tf, String> {
    let mut tf = Tf::ID;
    let mut rest = s.trim();
    while !rest.is_empty() {
        let open = rest.find('(').ok_or_else(|| format!("transform を読めません: {s}"))?;
        let close = rest.find(')').ok_or_else(|| format!("transform を読めません: {s}"))?;
        let name = rest[..open].trim().trim_start_matches(',').trim();
        let v = numbers(&rest[open + 1..close]);
        let t = match (name, v.as_slice()) {
            ("translate", [x]) => Tf::translate(*x, 0.0),
            ("translate", [x, y]) => Tf::translate(*x, *y),
            ("scale", [k]) => Tf { a: *k, d: *k, ..Tf::ID },
            ("scale", [x, y]) => Tf { a: *x, d: *y, ..Tf::ID },
            ("matrix", [a, b, c, d, e, f]) => Tf { a: *a, b: *b, c: *c, d: *d, e: *e, f: *f },
            ("rotate", [deg, rest @ ..]) => {
                let (s, c) = deg.to_radians().sin_cos();
                let r = Tf { a: c, b: s, c: -s, d: c, ..Tf::ID };
                match rest {
                    [cx, cy] => Tf::translate(*cx, *cy).then(&r).then(&Tf::translate(-cx, -cy)),
                    _ => r,
                }
            }
            ("skewX", [deg]) => Tf { c: deg.to_radians().tan(), ..Tf::ID },
            ("skewY", [deg]) => Tf { b: deg.to_radians().tan(), ..Tf::ID },
            _ => return Err(format!("読めない変換（{name}）")),
        };
        tf = tf.then(&t);
        rest = rest[close + 1..].trim();
    }
    Ok(tf)
}

fn named_color(s: &str) -> Option<&'static str> {
    Some(match s.to_ascii_lowercase().as_str() {
        "black" => "#000000",
        "white" => "#ffffff",
        "red" => "#ff0000",
        "green" => "#008000",
        "blue" => "#0000ff",
        "gray" | "grey" => "#808080",
        "yellow" => "#ffff00",
        "orange" => "#ffa500",
        _ => return None,
    })
}

/// 色をレシピの書き方（`#rrggbb` / `#rrggbbaa` / `currentColor` / `none`）にする。
fn color(s: &str, notes: &mut Notes) -> Option<String> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("transparent") {
        return Some("none".into());
    }
    if s.eq_ignore_ascii_case("currentcolor") {
        return Some("currentColor".into());
    }
    if let Some(h) = s.strip_prefix('#') {
        let h = h.to_ascii_lowercase();
        if h.len() == 3 && h.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(format!("#{}", h.chars().flat_map(|c| [c, c]).collect::<String>()));
        }
        if (h.len() == 6 || h.len() == 8) && h.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(format!("#{h}"));
        }
    }
    if let Some(c) = named_color(s) {
        return Some(c.into());
    }
    if let Some(inner) = s.strip_prefix("rgb(").and_then(|r| r.strip_suffix(')')) {
        let v = numbers(inner);
        if v.len() == 3 {
            return Some(format!("#{:02x}{:02x}{:02x}", v[0].clamp(0.0, 255.0) as u8, v[1].clamp(0.0, 255.0) as u8, v[2].clamp(0.0, 255.0) as u8));
        }
    }
    notes.add(format!("読めない色（{s}）は currentColor にしました"));
    Some("currentColor".into())
}

/// 要素の属性（と style 属性）で、受け継いだスタイルを上書きする。
fn apply_style(base: &St, attrs: &BTreeMap<String, String>, notes: &mut Notes) -> St {
    let mut st = base.clone();
    let mut decl: Vec<(String, String)> = attrs.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    if let Some(s) = attrs.get("style") {
        for d in s.split(';') {
            if let Some((k, v)) = d.split_once(':') {
                decl.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
    }
    // 同じ要素に属性と style の両方で書いてあれば、後の style だけが効く
    let mut own = None;
    for (k, v) in decl {
        match k.as_str() {
            "fill" => {
                if v.starts_with("url(") {
                    notes.add("グラデーション・模様の塗りは currentColor にしました".into());
                    st.fill = Some("currentColor".into());
                } else {
                    st.fill = color(&v, notes);
                }
            }
            "stroke" => {
                if v.starts_with("url(") {
                    notes.add("グラデーション・模様の線は currentColor にしました".into());
                    st.stroke = Some("currentColor".into());
                } else {
                    st.stroke = color(&v, notes);
                }
            }
            "stroke-width" => st.width = numbers(&v).first().copied(),
            "stroke-linecap" => st.cap = Some(v),
            "stroke-linejoin" => st.join = Some(if v == "miter-clip" || v == "arcs" { "miter".into() } else { v }),
            "opacity" => own = alpha_value(&v).or(own),
            "fill-opacity" => st.fill_opacity = alpha_value(&v).or(st.fill_opacity),
            "stroke-opacity" => st.stroke_opacity = alpha_value(&v).or(st.stroke_opacity),
            "fill-rule" if v == "evenodd" => notes.add("fill-rule=\"evenodd\" は扱えないので、穴が塗られることがあります".into()),
            "mask" | "clip-path" | "filter" => notes.add(format!("{k} は読み込みません")),
            _ => {}
        }
    }
    if let Some(o) = own {
        st.opacity = Some(st.opacity.unwrap_or(1.0) * o);
    }
    st
}

// ---- まとめて書く注意 ----

#[derive(Default)]
struct Notes(Vec<(String, usize)>);

impl Notes {
    fn add(&mut self, s: String) {
        if let Some(e) = self.0.iter_mut().find(|(t, _)| *t == s) {
            e.1 += 1;
        } else {
            self.0.push((s, 1));
        }
    }
    fn finish(self) -> Vec<String> {
        self.0.into_iter().map(|(s, n)| if n > 1 { format!("{s}（{n} か所）") } else { s }).collect()
    }
}

// ---- path ----

enum Part {
    Poly(Vec<P>, bool),
    /// 曲線のある部分: 節点（位置・入る側の取っ手・出る側の取っ手）と、閉じているか。
    Bez(Vec<BNode>, bool),
    /// 円弧 1 本: 中心・半径・開始角・終了角（時計回り）。
    Arc(P, f64, f64, f64),
    /// 楕円の円弧 1 本（軸が縦横のもの）: 中心・横半径・縦半径・開始角・終了角（中心からの向き、時計回り）。
    EArc(P, f64, f64, f64, f64),
}

#[derive(Clone, Copy)]
struct BNode {
    p: P,
    i: Option<P>,
    o: Option<P>,
}

fn bn(p: P) -> BNode {
    BNode { p, i: None, o: None }
}

/// 楕円の円弧（軸が縦横のもの）を、中心・半径と、中心から見た向きの開始角・終了角にする。傾いたものは None。
fn elliptic_lone(p1: P, p2: P, rx: f64, ry: f64, rot: f64, large: bool, sweep: bool) -> Option<(P, f64, f64, f64, f64)> {
    let m = rot.rem_euclid(180.0);
    if m > 1e-9 && (180.0 - m) > 1e-9 {
        return None;
    }
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx < 1e-12 || ry < 1e-12 || p1.dist(p2) < 1e-12 {
        return None;
    }
    let x1 = (p1.x - p2.x) / 2.0;
    let y1 = (p1.y - p2.y) / 2.0;
    let lam = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry);
    if lam > 1.0 {
        rx *= lam.sqrt();
        ry *= lam.sqrt();
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let k = (num / den).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let c = pt(k * rx * y1 / ry + (p1.x + p2.x) / 2.0, -k * ry * x1 / rx + (p1.y + p2.y) / 2.0);
    let a1 = deg((p1.y - c.y).atan2(p1.x - c.x));
    let a2 = deg((p2.y - c.y).atan2(p2.x - c.x));
    let (s, mut e) = if sweep { (a1, a2) } else { (a2, a1) };
    while e <= s + 1e-9 {
        e += 360.0;
    }
    Some((c, rx, ry, s, e))
}

/// 楕円の、中心から見た向き s〜e（度、時計回り）の部分を点列にする。
fn flatten_ellipse_dir(c: P, rx: f64, ry: f64, s: f64, e: f64) -> Vec<P> {
    let n = (((e - s) / 10.0).ceil() as usize).max(2);
    (0..=n)
        .map(|i| {
            let (sn, co) = (s + (e - s) * i as f64 / n as f64).to_radians().sin_cos();
            let k = 1.0 / ((co / rx).powi(2) + (sn / ry).powi(2)).sqrt();
            pt(c.x + co * k, c.y + sn * k)
        })
        .collect()
}

fn deg(v: f64) -> f64 {
    v.to_degrees()
}

/// SVG の円弧（端点の表し方）を中心の表し方にする。円でないものは None。
fn arc_center(p1: P, p2: P, rx: f64, ry: f64, rot: f64, large: bool, sweep: bool) -> Option<(P, f64, f64, f64)> {
    let _ = rot;
    if (rx - ry).abs() > 1e-6 * rx.max(ry).max(1.0) {
        return None;
    }
    let mut r = rx.abs();
    let mx = (p1.x - p2.x) / 2.0;
    let my = (p1.y - p2.y) / 2.0;
    let d2 = mx * mx + my * my;
    if d2 < 1e-18 || r < 1e-12 {
        return None;
    }
    if d2 > r * r {
        r = d2.sqrt();
    }
    let k = ((r * r - d2) / d2).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let c = pt(k * my + (p1.x + p2.x) / 2.0, -k * mx + (p1.y + p2.y) / 2.0);
    let a1 = deg((p1.y - c.y).atan2(p1.x - c.x));
    let a2 = deg((p2.y - c.y).atan2(p2.x - c.x));
    // レシピの円弧は開始角から時計回り（y 下向きで角度が増える向き）
    let (s, mut e) = if sweep { (a1, a2) } else { (a2, a1) };
    while e <= s + 1e-9 {
        e += 360.0;
    }
    Some((c, r, s, e))
}

fn flatten_arc(c: P, r: f64, s: f64, e: f64) -> Vec<P> {
    let n = (((e - s) / 15.0).ceil() as usize).max(2);
    (0..=n).map(|i| {
        let a = (s + (e - s) * i as f64 / n as f64).to_radians();
        pt(c.x + r * a.cos(), c.y + r * a.sin())
    }).collect()
}

/// 一般の楕円の円弧を点列にする（SVG 仕様の F.6.5 の式）。
fn flatten_elliptic(p1: P, p2: P, rx: f64, ry: f64, rot: f64, large: bool, sweep: bool) -> Vec<P> {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx < 1e-12 || ry < 1e-12 {
        return vec![p1, p2];
    }
    let phi = rot.to_radians();
    let (cs, sn) = (phi.cos(), phi.sin());
    let dx = (p1.x - p2.x) / 2.0;
    let dy = (p1.y - p2.y) / 2.0;
    let x1 = cs * dx + sn * dy;
    let y1 = -sn * dx + cs * dy;
    let lam = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry);
    if lam > 1.0 {
        rx *= lam.sqrt();
        ry *= lam.sqrt();
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let k = (num / den).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let cxp = k * rx * y1 / ry;
    let cyp = -k * ry * x1 / rx;
    let cx = cs * cxp - sn * cyp + (p1.x + p2.x) / 2.0;
    let cy = sn * cxp + cs * cyp + (p1.y + p2.y) / 2.0;
    let ang = |ux: f64, uy: f64, vx: f64, vy: f64| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let t1 = ang(1.0, 0.0, (x1 - cxp) / rx, (y1 - cyp) / ry);
    let mut dt = ang((x1 - cxp) / rx, (y1 - cyp) / ry, (-x1 - cxp) / rx, (-y1 - cyp) / ry);
    if !sweep && dt > 0.0 {
        dt -= std::f64::consts::TAU;
    } else if sweep && dt < 0.0 {
        dt += std::f64::consts::TAU;
    }
    let n = ((dt.abs().to_degrees() / 15.0).ceil() as usize).max(2);
    (0..=n)
        .map(|i| {
            let t = t1 + dt * i as f64 / n as f64;
            let (x, y) = (rx * t.cos(), ry * t.sin());
            pt(cs * x - sn * y + cx, sn * x + cs * y + cy)
        })
        .collect()
}

fn cubic(a: P, b: P, c: P, d: P) -> Vec<P> {
    (1..=8)
        .map(|i| {
            let t = i as f64 / 8.0;
            let u = 1.0 - t;
            pt(
                u * u * u * a.x + 3.0 * u * u * t * b.x + 3.0 * u * t * t * c.x + t * t * t * d.x,
                u * u * u * a.y + 3.0 * u * u * t * b.y + 3.0 * u * t * t * c.y + t * t * t * d.y,
            )
        })
        .collect()
}

/// path の d を部分ごとに読む（座標は変換前）。
fn parse_path(d: &str, notes: &mut Notes) -> Vec<Part> {
    // 命令と数を順に取り出す
    let mut toks: Vec<(char, Vec<f64>)> = Vec::new();
    let mut cur: Option<(char, String)> = None;
    for ch in d.chars() {
        if ch.is_ascii_alphabetic() && ch != 'e' && ch != 'E' {
            if let Some((c, s)) = cur.take() {
                toks.push((c, numbers(&s)));
            }
            cur = Some((ch, String::new()));
        } else if let Some((_, s)) = cur.as_mut() {
            s.push(ch);
        }
    }
    if let Some((c, s)) = cur.take() {
        toks.push((c, numbers(&s)));
    }
    let mut parts: Vec<Part> = Vec::new();
    let mut pts: Vec<P> = Vec::new();
    // 今の部分が「M + 円弧 1 本」だけかどうか
    let mut lone_arc: Option<(P, f64, f64, f64, f64)> = None;
    let mut segs = 0usize;
    // 今の部分にある（円の）円弧の数
    let mut arcs = 0usize;
    // 今の部分の節点（曲線のある部分をパスにするため、折れ線の点と並べて持つ）
    let mut nodes: Vec<BNode> = Vec::new();
    let mut curved = false;
    let mut p = pt(0.0, 0.0);
    let mut start = p;
    let mut last_ctrl: Option<P> = None;
    // ほかの線とつながった円弧をパスにしたか
    let mut linked_arcs = false;
    // 曲線（C/S/Q/T）か、ほかの線につながった円弧があればパスにする
    let flush = |pts: &mut Vec<P>, nodes: &mut Vec<BNode>, parts: &mut Vec<Part>, closed: bool, lone: &mut Option<(P, f64, f64, f64, f64)>, segs: usize, bez: bool| {
        if let (Some((c, rx, ry, s, e)), 1) = (lone.take(), segs) {
            parts.push(if (rx - ry).abs() <= 1e-9 * rx.max(1.0) { Part::Arc(c, rx, s, e) } else { Part::EArc(c, rx, ry, s, e) });
        } else if bez && nodes.len() >= 2 {
            let mut ns = std::mem::take(nodes);
            // 閉じたとき、最後の節点が始まりと重なれば 1 つにまとめる
            if closed && ns.len() > 2 && ns[0].p.dist(ns[ns.len() - 1].p) < 1e-9 {
                let last = ns.pop().unwrap();
                ns[0].i = last.i;
            }
            parts.push(Part::Bez(ns, closed));
        } else if pts.len() >= 2 {
            parts.push(Part::Poly(std::mem::take(pts), closed));
        }
        pts.clear();
        nodes.clear();
        *lone = None;
    };
    // 今の部分に曲線（C/S/Q/T）があるか
    let mut part_curved = false;
    for (cmd, v) in toks {
        let rel = cmd.is_ascii_lowercase();
        let base = |p: P| if rel { p } else { pt(0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            'M' => {
                let bez = part_curved || (arcs > 0 && !(lone_arc.is_some() && segs == 1));
                if bez && !part_curved {
                    linked_arcs = true;
                }
                arcs = 0;
                flush(&mut pts, &mut nodes, &mut parts, false, &mut lone_arc, segs, bez);
                part_curved = false;
                segs = 0;
                for (i, xy) in v.as_chunks::<2>().0.iter().enumerate() {
                    let o = base(p);
                    p = pt(o.x + xy[0], o.y + xy[1]);
                    if i == 0 {
                        start = p;
                    } else {
                        segs += 1;
                    }
                    pts.push(p);
                    nodes.push(bn(p));
                }
                last_ctrl = None;
            }
            'L' => {
                for xy in v.as_chunks::<2>().0 {
                    let o = base(p);
                    p = pt(o.x + xy[0], o.y + xy[1]);
                    pts.push(p);
                    nodes.push(bn(p));
                    segs += 1;
                }
                last_ctrl = None;
            }
            'H' => {
                for x in &v {
                    p = pt(if rel { p.x + x } else { *x }, p.y);
                    pts.push(p);
                    nodes.push(bn(p));
                    segs += 1;
                }
                last_ctrl = None;
            }
            'V' => {
                for y in &v {
                    p = pt(p.x, if rel { p.y + y } else { *y });
                    pts.push(p);
                    nodes.push(bn(p));
                    segs += 1;
                }
                last_ctrl = None;
            }
            'C' | 'S' | 'Q' | 'T' => {
                let up = cmd.to_ascii_uppercase();
                let n = match up {
                    'C' => 6,
                    'S' | 'Q' => 4,
                    _ => 2,
                };
                for c in v.chunks_exact(n) {
                    let o = base(p);
                    let q = |i: usize| pt(o.x + c[i], o.y + c[i + 1]);
                    let refl = last_ctrl.map(|k| pt(2.0 * p.x - k.x, 2.0 * p.y - k.y)).unwrap_or(p);
                    let (b1, b2, end) = match up {
                        'C' => (q(0), q(2), q(4)),
                        'S' => (refl, q(0), q(2)),
                        'Q' | 'T' => {
                            let ctrl = if up == 'Q' { q(0) } else { refl };
                            let end = if up == 'Q' { q(2) } else { q(0) };
                            last_ctrl = Some(ctrl);
                            // 2 次を 3 次に直す
                            let b1 = pt(p.x + 2.0 / 3.0 * (ctrl.x - p.x), p.y + 2.0 / 3.0 * (ctrl.y - p.y));
                            let b2 = pt(end.x + 2.0 / 3.0 * (ctrl.x - end.x), end.y + 2.0 / 3.0 * (ctrl.y - end.y));
                            pts.extend(cubic(p, b1, b2, end));
                            if let Some(l) = nodes.last_mut() {
                                l.o = Some(b1);
                            }
                            nodes.push(BNode { p: end, i: Some(b2), o: None });
                            p = end;
                            segs += 2;
                            curved = true;
                            part_curved = true;
                            continue;
                        }
                        _ => unreachable!(),
                    };
                    pts.extend(cubic(p, b1, b2, end));
                    if let Some(l) = nodes.last_mut() {
                        l.o = Some(b1);
                    }
                    nodes.push(BNode { p: end, i: Some(b2), o: None });
                    last_ctrl = Some(b2);
                    p = end;
                    segs += 2;
                    curved = true;
                    part_curved = true;
                }
                if up == 'C' || up == 'S' {
                    // last_ctrl は最後の曲線のもの
                }
            }
            'A' => {
                for a in v.as_chunks::<7>().0 {
                    let o = base(p);
                    let end = pt(o.x + a[5], o.y + a[6]);
                    let (large, sweep) = (a[3] != 0.0, a[4] != 0.0);
                    match arc_center(p, end, a[0], a[1], a[2], large, sweep) {
                        Some((c, r, s, e)) => {
                            arcs += 1;
                            if segs == 0 && pts.len() == 1 {
                                lone_arc = Some((c, r, r, s, e));
                            }
                            let mut f = flatten_arc(c, r, s, e);
                            if !sweep {
                                f.reverse();
                            }
                            pts.extend(f.into_iter().skip(1));
                            // パスにするときのために、円弧を 3 次ベジェ曲線に直しておく
                            let cubics = if sweep { crate::geom::arc_to_cubics(c, r, s, e) } else { crate::geom::arc_to_cubics(c, r, e, s) };
                            let k = cubics.len();
                            for (j, (c1, c2, q)) in cubics.into_iter().enumerate() {
                                if let Some(l) = nodes.last_mut() {
                                    l.o = Some(c1);
                                }
                                nodes.push(BNode { p: if j + 1 == k { end } else { q }, i: Some(c2), o: None });
                            }
                        }
                        None => {
                            let f = flatten_elliptic(p, end, a[0], a[1], a[2], large, sweep);
                            nodes.extend(f.iter().skip(1).map(|q| bn(*q)));
                            pts.extend(f.into_iter().skip(1));
                            match elliptic_lone(p, end, a[0], a[1], a[2], large, sweep) {
                                // M + 楕円の円弧 1 本なら、楕円の円弧（start・end）として読む
                                Some(le) if segs == 0 && pts.len() > 1 && lone_arc.is_none() && start.dist(p) < 1e-12 => {
                                    arcs += 1;
                                    lone_arc = Some(le);
                                }
                                _ => {
                                    notes.add("傾いた・ほかの線とつながった楕円の円弧は折れ線で近似しました".into());
                                    segs += 1;
                                }
                            }
                        }
                    }
                    p = end;
                    segs += 1;
                }
                last_ctrl = None;
            }
            'Z' => {
                if lone_arc.is_some() {
                    segs += 1;
                }
                if pts.last().is_some_and(|l| l.dist(start) < 1e-9) && pts.len() > 1 {
                    pts.pop();
                }
                let bez = part_curved || (arcs > 0 && !(lone_arc.is_some() && segs == 1));
                if bez && !part_curved {
                    linked_arcs = true;
                }
                arcs = 0;
                flush(&mut pts, &mut nodes, &mut parts, true, &mut lone_arc, segs, bez);
                part_curved = false;
                segs = 0;
                p = start;
                pts.push(p);
                nodes.push(bn(p));
                last_ctrl = None;
            }
            _ => notes.add(format!("path の命令 {cmd} は読めません")),
        }
    }
    let bez = part_curved || (arcs > 0 && !(lone_arc.is_some() && segs == 1));
    if bez && !part_curved {
        linked_arcs = true;
    }
    flush(&mut pts, &mut nodes, &mut parts, false, &mut lone_arc, segs, bez);
    if curved {
        notes.add("曲線（C/S/Q/T）のある部分はパス（3 次ベジェ曲線）として読みました".into());
    }
    if linked_arcs {
        notes.add("ほかの線とつながった円弧は、パスの曲線（3 次ベジェ）に直しました".into());
    }
    parts
}

// ---- 本体 ----

fn r2(v: f64) -> Num {
    let v = (v * 10000.0).round() / 10000.0;
    Num::lit(if v == 0.0 { 0.0 } else { v })
}

fn attr_f(a: &BTreeMap<String, String>, k: &str) -> f64 {
    a.get(k).and_then(|s| numbers(s).first().copied()).unwrap_or(0.0)
}

fn valid_id(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// SVG を読んでレシピの下書きを作る。
pub fn from_svg(text: &str, name: &str) -> Result<Imported, String> {
    let toks = tokenize(text)?;
    let mut notes = Notes::default();
    let mut recipe = Recipe { name: name.to_string(), canvas: Default::default(), parameters: Params(Vec::new()), ..Recipe::default() };
    // 各階層の (要素名, スタイル, 変換)
    let mut stack: Vec<(String, St, Tf)> = Vec::new();
    // 中身を読まない要素の深さ
    let mut skip_depth: Option<usize> = None;
    let mut root: Option<St> = None;
    let mut used: Vec<String> = Vec::new();
    let mut count: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut new_id = |want: Option<&String>, kind: &'static str, used: &mut Vec<String>| -> String {
        if let Some(w) = want.filter(|w| valid_id(w) && !used.contains(w)) {
            used.push(w.clone());
            return w.clone();
        }
        loop {
            let n = count.entry(kind).or_insert(0);
            *n += 1;
            let id = format!("{kind}{n}");
            if !used.contains(&id) {
                used.push(id.clone());
                return id;
            }
        }
    };
    for t in toks {
        let (tag, attrs, empty) = match t {
            Tok::Close(n) => {
                if stack.last().is_some_and(|(s, _, _)| *s == n) {
                    stack.pop();
                    if skip_depth.is_some_and(|d| stack.len() < d) {
                        skip_depth = None;
                    }
                }
                continue;
            }
            Tok::Open { name, attrs, empty } => (name, attrs, empty),
        };
        let tag = tag.rsplit(':').next().unwrap_or(&tag).to_string();
        let (parent_st, parent_tf) = stack.last().map(|(_, s, t)| (s.clone(), *t)).unwrap_or_default_pair();
        if skip_depth.is_some() {
            if !empty {
                stack.push((tag, parent_st, parent_tf));
            }
            continue;
        }
        let st = apply_style(&parent_st, &attrs, &mut notes);
        let local = match attrs.get("transform").map(|s| parse_transform(s)) {
            Some(Ok(t)) => t,
            Some(Err(e)) => {
                notes.add(format!("{e} の付いた要素は飛ばしました"));
                if !empty {
                    stack.push((tag, st, parent_tf));
                    skip_depth = Some(stack.len());
                }
                continue;
            }
            None => Tf::ID,
        };
        let mut tf = parent_tf.then(&local);
        match tag.as_str() {
            "svg" if root.is_none() => {
                let vb = attrs.get("viewBox").map(|s| numbers(s)).filter(|v| v.len() == 4);
                let (w, h) = match &vb {
                    Some(v) => (v[2], v[3]),
                    None => (attr_f(&attrs, "width").max(1.0), attr_f(&attrs, "height").max(1.0)),
                };
                if let Some(v) = &vb {
                    tf = tf.then(&Tf::translate(-v[0], -v[1]));
                }
                recipe.canvas = Canvas { width: r2(w), height: r2(h), padding: Num::lit(0.0), background: None, extra: Default::default() };
                // SVG の既定（塗りは黒、線はなし、幅 1）を埋めたものをレシピの既定にする
                let full = St {
                    fill: st.fill.clone().or(Some("#000000".into())),
                    stroke: st.stroke.clone().or(Some("none".into())),
                    width: st.width.or(Some(1.0)),
                    cap: st.cap.clone().or(Some("butt".into())),
                    join: st.join.clone().or(Some("miter".into())),
                    ..st.clone()
                };
                recipe.style = Style {
                    fill: full.fill.clone(),
                    stroke: full.stroke.clone(),
                    stroke_width: full.width.map(r2),
                    cap: full.cap.clone(),
                    join: full.join.clone(),
                    opacity: full.alpha().0.map(r2),
                    extra: Default::default(),
                };
                root = Some(full.clone());
                if !empty {
                    stack.push((tag, full, tf));
                }
                continue;
            }
            "g" | "a" | "svg" => {
                if !empty {
                    stack.push((tag, st, tf));
                }
                continue;
            }
            "defs" | "clipPath" | "mask" | "symbol" | "linearGradient" | "radialGradient" | "pattern" | "filter" | "style" | "metadata" | "title" | "desc" | "marker" => {
                if !matches!(tag.as_str(), "title" | "desc" | "metadata" | "defs") {
                    notes.add(format!("<{tag}> は読み込みません"));
                }
                if tag == "style" {
                    notes.add("<style> の CSS は読み込みません（属性と style=\"…\" だけ読みます）".into());
                }
                if !empty {
                    stack.push((tag, st, tf));
                    skip_depth = Some(stack.len());
                }
                continue;
            }
            _ => {}
        }
        if root.is_none() {
            continue;
        }
        let rs = root.clone().unwrap_or_default();
        let mut ents: Vec<Entity> = Vec::new();
        let scale = tf.scale();
        match tag.as_str() {
            "line" => {
                let a = tf.ap(pt(attr_f(&attrs, "x1"), attr_f(&attrs, "y1")));
                let b = tf.ap(pt(attr_f(&attrs, "x2"), attr_f(&attrs, "y2")));
                ents.push(Entity { kind: "line".into(), x1: Some(r2(a.x)), y1: Some(r2(a.y)), x2: Some(r2(b.x)), y2: Some(r2(b.y)), ..Default::default() });
            }
            "rect" => {
                let (x0, y0) = (attr_f(&attrs, "x"), attr_f(&attrs, "y"));
                let (w0, h0) = (attr_f(&attrs, "width"), attr_f(&attrs, "height"));
                let r0 = attrs.get("rx").or(attrs.get("ry")).and_then(|s| numbers(s).first().copied()).unwrap_or(0.0);
                if attrs.contains_key("rx") && attrs.contains_key("ry") && (attr_f(&attrs, "rx") - attr_f(&attrs, "ry")).abs() > 1e-6 {
                    notes.add("rect の rx と ry が違うものは rx にそろえました".into());
                }
                if let Some((sx, sy)) = tf.axis() {
                    let a = tf.ap(pt(x0, y0));
                    let (w, h) = (w0 * sx, h0 * sy);
                    let (x, w) = if w < 0.0 { (a.x + w, -w) } else { (a.x, w) };
                    let (y, h) = if h < 0.0 { (a.y + h, -h) } else { (a.y, h) };
                    let mut e = Entity { kind: "rect".into(), x: Some(r2(x)), y: Some(r2(y)), w: Some(r2(w)), h: Some(r2(h)), ..Default::default() };
                    if r0 > 0.0 {
                        e.r = Some(r2(r0 * scale));
                    }
                    ents.push(e);
                } else {
                    // 回転・傾きのある矩形は閉じた折れ線（角丸は round で残す）
                    let corners = [pt(x0, y0), pt(x0 + w0, y0), pt(x0 + w0, y0 + h0), pt(x0, y0 + h0)];
                    let pts: Vec<P> = corners.iter().map(|q| tf.ap(*q)).collect();
                    let mut e = poly(&pts, true);
                    if r0 > 0.0 {
                        e.round = Some(r2(r0 * scale));
                    }
                    ents.push(e);
                }
            }
            "circle" | "ellipse" => {
                let c0 = pt(attr_f(&attrs, "cx"), attr_f(&attrs, "cy"));
                let c = tf.ap(c0);
                let (rx0, ry0) = if tag == "circle" {
                    let r = attr_f(&attrs, "r");
                    (r, r)
                } else {
                    (attr_f(&attrs, "rx"), attr_f(&attrs, "ry"))
                };
                let circle = |r: f64| Entity { kind: "circle".into(), cx: Some(r2(c.x)), cy: Some(r2(c.y)), r: Some(r2(r)), ..Default::default() };
                let ellipse = |rx: f64, ry: f64| Entity { kind: "ellipse".into(), cx: Some(r2(c.x)), cy: Some(r2(c.y)), rx: Some(r2(rx)), ry: Some(r2(ry)), ..Default::default() };
                let (a, b, cc, d) = (tf.a, tf.b, tf.c, tf.d);
                let uniform_ortho = (a * a + b * b - cc * cc - d * d).abs() < 1e-9 && (a * cc + b * d).abs() < 1e-9;
                if (rx0 - ry0).abs() < 1e-12 && uniform_ortho {
                    // 円は回転・反転・一様な拡大で円のまま
                    ents.push(circle(rx0 * a.hypot(b)));
                } else if let Some((sx, sy)) = tf.axis() {
                    let (rx, ry) = (rx0 * sx.abs(), ry0 * sy.abs());
                    ents.push(if (rx - ry).abs() < 1e-9 { circle(rx) } else { ellipse(rx, ry) });
                } else if let Some((k, rot)) = tf.similarity().filter(|(_, rot)| (rot.rem_euclid(180.0) - 90.0).abs() < 1e-6) {
                    // 90° の回転は縦横を入れ替えた楕円
                    let _ = rot;
                    ents.push(ellipse(ry0 * k, rx0 * k));
                } else {
                    let pts: Vec<P> = (0..48)
                        .map(|i| {
                            let t = (i as f64 * 7.5).to_radians();
                            tf.ap(pt(c0.x + rx0 * t.cos(), c0.y + ry0 * t.sin()))
                        })
                        .collect();
                    notes.add("回転した楕円は折れ線で近似しました".into());
                    ents.push(poly(&pts, true));
                }
            }
            "polyline" | "polygon" => {
                let v = numbers(attrs.get("points").map(String::as_str).unwrap_or(""));
                let pts: Vec<P> = v.as_chunks::<2>().0.iter().map(|c| tf.ap(pt(c[0], c[1]))).collect();
                if pts.len() >= 2 {
                    ents.push(poly(&pts, tag == "polygon"));
                }
            }
            "path" => {
                for part in parse_path(attrs.get("d").map(String::as_str).unwrap_or(""), &mut notes) {
                    match part {
                        Part::Poly(pts, closed) => {
                            let pts: Vec<P> = pts.iter().map(|p| tf.ap(*p)).collect();
                            ents.push(poly(&pts, closed));
                        }
                        Part::Bez(ns, closed) => {
                            // 変換（回転・傾きも）は、節点と取っ手に掛ければ曲線にもそのまま掛かる
                            let num = |q: P| (r2(q.x), r2(q.y));
                            let nodes = ns
                                .iter()
                                .map(|b| {
                                    let (x, y) = num(tf.ap(b.p));
                                    let (ix, iy) = b.i.map(|q| num(tf.ap(q))).unzip();
                                    let (ox, oy) = b.o.map(|q| num(tf.ap(q))).unzip();
                                    crate::recipe::Node { x, y, ix, iy, ox, oy, extra: Default::default() }
                                })
                                .collect();
                            ents.push(Entity { kind: "path".into(), paths: Some(vec![crate::recipe::SubPath { closed, nodes, extra: Default::default() }]), ..Default::default() });
                        }
                        Part::Arc(c0, r0, s0, e0) if tf_uniform_ortho(&tf) => {
                            // 回転・反転・一様な拡大: 端の点を写して角度を取り直す（反転なら向きが逆になるので入れ替える）
                            let c = tf.ap(c0);
                            let r = r0 * tf.a.hypot(tf.b);
                            let ang = |deg: f64| {
                                let q = tf.ap(pt(c0.x + r0 * deg.to_radians().cos(), c0.y + r0 * deg.to_radians().sin()));
                                (q.y - c.y).atan2(q.x - c.x).to_degrees()
                            };
                            let (mut s, mut e) = if tf.a * tf.d - tf.b * tf.c > 0.0 { (ang(s0), ang(e0)) } else { (ang(e0), ang(s0)) };
                            if e0 - s0 >= 359.99 {
                                e = s + 360.0;
                            }
                            while e <= s + 1e-9 {
                                e += 360.0;
                            }
                            if s < 0.0 {
                                s += 360.0;
                                e += 360.0;
                            }
                            if e - s >= 359.99 {
                                ents.push(Entity { kind: "circle".into(), cx: Some(r2(c.x)), cy: Some(r2(c.y)), r: Some(r2(r)), ..Default::default() });
                            } else {
                                ents.push(Entity {
                                    kind: "arc".into(),
                                    cx: Some(r2(c.x)),
                                    cy: Some(r2(c.y)),
                                    r: Some(r2(r)),
                                    start: Some(r2(s)),
                                    end: Some(r2(e)),
                                    ..Default::default()
                                });
                            }
                        }
                        Part::EArc(c0, rx0, ry0, s0, e0) if tf.b.abs() < 1e-12 && tf.c.abs() < 1e-12 && tf.a > 0.0 && tf.d > 0.0 => {
                            // 縦横の拡大と移動だけ: 中心から見た向きは、縦横の比の分だけ変わる
                            let ang = |deg: f64| {
                                let (sn, co) = deg.to_radians().sin_cos();
                                (tf.d * sn).atan2(tf.a * co).to_degrees()
                            };
                            let (mut s, mut e) = (ang(s0), ang(e0));
                            while e <= s + 1e-9 {
                                e += 360.0;
                            }
                            if s < 0.0 {
                                s += 360.0;
                                e += 360.0;
                            }
                            let c = tf.ap(c0);
                            ents.push(Entity {
                                kind: "ellipse".into(),
                                cx: Some(r2(c.x)),
                                cy: Some(r2(c.y)),
                                rx: Some(r2(rx0 * tf.a)),
                                ry: Some(r2(ry0 * tf.d)),
                                start: Some(r2(s)),
                                end: Some(r2(e)),
                                ..Default::default()
                            });
                        }
                        Part::EArc(c, rx, ry, s, e) => {
                            let pts: Vec<P> = flatten_ellipse_dir(c, rx, ry, s, e).iter().map(|p| tf.ap(*p)).collect();
                            notes.add("傾きのある変換の付いた楕円の円弧は折れ線で近似しました".into());
                            ents.push(poly(&pts, false));
                        }
                        Part::Arc(c, r, s, e) => {
                            let pts: Vec<P> = flatten_arc(c, r, s, e).iter().map(|p| tf.ap(*p)).collect();
                            notes.add("縦横の比が違う・傾きのある変換の付いた円弧は折れ線で近似しました".into());
                            ents.push(poly(&pts, false));
                        }
                    }
                }
            }
            "text" | "image" | "use" | "foreignObject" | "tspan" => {
                notes.add(format!("<{tag}> は読み込みません"));
                if !empty {
                    stack.push((tag, st, tf));
                    skip_depth = Some(stack.len());
                }
                continue;
            }
            _ => {}
        }
        // スタイル: 既定と違うところだけ
        let (alpha, lost) = st.alpha();
        if lost {
            notes.add("線と塗りで違う不透明度は、線のほうに合わせました".into());
        }
        let es = Style {
            fill: st.fill.clone().filter(|f| Some(f) != rs.fill.as_ref()),
            stroke: st.stroke.clone().filter(|f| Some(f) != rs.stroke.as_ref()),
            stroke_width: st.width.map(|w| w * scale).filter(|w| Some(*w) != rs.width).map(r2),
            cap: st.cap.clone().filter(|f| Some(f) != rs.cap.as_ref()),
            join: st.join.clone().filter(|f| Some(f) != rs.join.as_ref()),
            opacity: alpha.filter(|o| Some(*o) != rs.alpha().0).map(r2),
            extra: Default::default(),
        };
        let n = ents.len();
        for (i, mut e) in ents.into_iter().enumerate() {
            let kind: &'static str = match e.kind.as_str() {
                "line" => "line",
                "rect" => "rect",
                "circle" => "circle",
                "ellipse" => "ellipse",
                "arc" => "arc",
                "path" => "path",
                _ => "polyline",
            };
            let want = attrs.get("id").filter(|_| n == 1 || i == 0);
            e.id = new_id(want, kind, &mut used);
            e.style = es.clone();
            recipe.entities.push(e);
        }
        if !empty {
            stack.push((tag, st, tf));
        }
    }
    if root.is_none() {
        return Err("<svg> 要素が見つかりません".into());
    }
    if recipe.entities.is_empty() {
        notes.add("読み込める図形がありませんでした".into());
    }
    Ok(Imported { recipe, notes: notes.finish() })
}

fn poly(pts: &[P], closed: bool) -> Entity {
    let mut pts: Vec<P> = pts.to_vec();
    pts.dedup_by(|a, b| a.dist(*b) < 1e-9);
    if closed && pts.len() > 2 && pts.first().unwrap().dist(*pts.last().unwrap()) < 1e-9 {
        pts.pop();
    }
    if pts.len() == 2 && !closed {
        return Entity {
            kind: "line".into(),
            x1: Some(r2(pts[0].x)),
            y1: Some(r2(pts[0].y)),
            x2: Some(r2(pts[1].x)),
            y2: Some(r2(pts[1].y)),
            ..Default::default()
        };
    }
    Entity { kind: "polyline".into(), points: Some(pts.iter().map(|p| [r2(p.x), r2(p.y)]).collect()), closed, ..Default::default() }
}

trait PairDefault {
    fn unwrap_or_default_pair(self) -> (St, Tf);
}

impl PairDefault for Option<(St, Tf)> {
    fn unwrap_or_default_pair(self) -> (St, Tf) {
        self.unwrap_or((St::default(), Tf::ID))
    }
}

/// 回転・反転・一様な拡大（円が円のまま写る）。
fn tf_uniform_ortho(t: &Tf) -> bool {
    let k = (t.a * t.a + t.b * t.b).max(1e-12);
    ((t.a * t.a + t.b * t.b - t.c * t.c - t.d * t.d).abs() < 1e-9 * k) && ((t.a * t.c + t.b * t.d).abs() < 1e-9 * k) && k > 1e-12
}
