//! レシピ（JSON）のデータ構造。これがアイコンの正本で、画面の図形はここから生成される。

use std::fmt;

use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// 数値、または式の文字列。
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Num {
    Lit(f64),
    Expr(String),
}

impl Num {
    pub fn is_expr(&self) -> bool {
        matches!(self, Num::Expr(_))
    }
    /// 表示・編集用の文字列。
    pub fn to_text(&self) -> String {
        match self {
            Num::Lit(v) => fmt_num(*v),
            Num::Expr(s) => s.clone(),
        }
    }
    /// 入力欄の文字列から作る（数値として読めれば数値、それ以外は式）。
    pub fn from_text(s: &str) -> Num {
        let t = s.trim();
        match t.parse::<f64>() {
            Ok(v) if v.is_finite() => Num::Lit(v),
            _ => Num::Expr(t.to_string()),
        }
    }
    /// 書き戻し用に小数 4 桁へ丸めた数値。
    pub fn lit(v: f64) -> Num {
        Num::Lit(round4(v))
    }
}

impl From<f64> for Num {
    fn from(v: f64) -> Self {
        Num::Lit(v)
    }
}
impl From<&str> for Num {
    fn from(s: &str) -> Self {
        Num::Expr(s.to_string())
    }
}

pub fn round4(v: f64) -> f64 {
    let r = (v * 10000.0).round() / 10000.0;
    if r == 0.0 { 0.0 } else { r }
}

/// 数値を短い文字列にする（小数 4 桁まで、末尾の 0 は省く）。
pub fn fmt_num(v: f64) -> String {
    let mut s = format!("{:.4}", round4(v));
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" { "0".to_string() } else { s }
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}
fn is_true(v: &bool) -> bool {
    *v
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    #[serde(default = "Canvas::default_size")]
    pub width: Num,
    #[serde(default = "Canvas::default_size")]
    pub height: Num,
    /// 余白（ガイド表示用。図形からは `$pad` で参照できる）。
    #[serde(default = "Canvas::default_padding")]
    pub padding: Num,
    /// 背景色（なければ透明）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// 知らない項目（そのまま残す）。
    #[serde(flatten, default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: Extra,
}

impl Canvas {
    fn default_size() -> Num {
        Num::Lit(24.0)
    }
    fn default_padding() -> Num {
        Num::Lit(2.0)
    }
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            width: Self::default_size(),
            height: Self::default_size(),
            padding: Self::default_padding(),
            background: None,
            extra: Extra::new(),
        }
    }
}

/// 名前付きパラメータ。
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub value: Num,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    /// パラメータ欄での見出し（同じ見出しのものをまとめて折りたためる）。
    pub group: Option<String>,
}

impl Param {
    /// 値を変える。数値が範囲（min〜max）の外なら、その値まで範囲を広げる。
    /// 戻り値は広げた範囲の説明（「max を 6 に」など。広げなければ None）。
    pub fn set_value_widening(&mut self, value: Num) -> Option<String> {
        let mut msg = None;
        if let Num::Lit(v) = value {
            if self.max.is_some_and(|m| v > m) {
                self.max = Some(v);
                msg = Some(format!("max を {} に", fmt_num(v)));
            }
            if self.min.is_some_and(|m| v < m) {
                self.min = Some(v);
                msg = Some(format!("min を {} に", fmt_num(v)));
            }
        }
        self.value = value;
        msg
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum ParamRepr {
    Plain(Num),
    Full {
        value: Num,
        #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "ser_opt_f64")]
        min: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "ser_opt_f64")]
        max: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "ser_opt_f64")]
        step: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
    },
}

/// 整数値は `24.0` ではなく `24` と書く（人や AI が読みやすいように）。
fn ser_f64<S: Serializer>(v: f64, s: S) -> Result<S::Ok, S::Error> {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        s.serialize_i64(v as i64)
    } else {
        s.serialize_f64(v)
    }
}

pub(crate) fn ser_opt_f64<S: Serializer>(v: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(v) => ser_f64(*v, s),
        None => s.serialize_none(),
    }
}

impl Serialize for Num {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Num::Lit(v) => ser_f64(*v, s),
            Num::Expr(e) => s.serialize_str(e),
        }
    }
}

/// パラメータの一覧。JSON では `{"padding": 2, "stroke_width": {"value": 2, "min": 1, "max": 3}}` の形で、書いた順を保つ。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Params(pub Vec<Param>);

impl Params {
    pub fn get(&self, name: &str) -> Option<&Param> {
        self.0.iter().find(|p| p.name == name)
    }
    pub fn get_mut(&mut self, name: &str) -> Option<&mut Param> {
        self.0.iter_mut().find(|p| p.name == name)
    }
}

impl Serialize for Params {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(self.0.len()))?;
        for p in &self.0 {
            if p.min.is_none() && p.max.is_none() && p.step.is_none() && p.group.is_none() {
                m.serialize_entry(&p.name, &p.value)?;
            } else {
                m.serialize_entry(
                    &p.name,
                    &ParamRepr::Full {
                        value: p.value.clone(),
                        min: p.min,
                        max: p.max,
                        step: p.step,
                        group: p.group.clone(),
                    },
                )?;
            }
        }
        m.end()
    }
}

impl<'de> Deserialize<'de> for Params {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Params;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("パラメータのオブジェクト（名前: 値）")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Params, A::Error> {
                let mut out = Vec::new();
                while let Some((name, repr)) = map.next_entry::<String, ParamRepr>()? {
                    let p = match repr {
                        ParamRepr::Plain(value) => Param {
                            name,
                            value,
                            min: None,
                            max: None,
                            step: None,
                            group: None,
                        },
                        ParamRepr::Full {
                            value,
                            min,
                            max,
                            step,
                            group,
                        } => Param {
                            name,
                            value,
                            min,
                            max,
                            step,
                            group,
                        },
                    };
                    out.push(p);
                }
                Ok(Params(out))
            }
        }
        d.deserialize_map(V)
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Style {
    /// 線の色（`#rrggbb` / `#rrggbbaa` / `currentColor` / `none`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_width: Option<Num>,
    /// `butt` / `round` / `square`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap: Option<String>,
    /// `miter` / `round` / `bevel`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join: Option<String>,
    /// 不透明度 0〜1（線と塗りの両方に掛かる。式可）。2 色調のアイコンの薄い側などに使う。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<Num>,
    /// 知らない項目（そのまま残す）。
    #[serde(flatten, default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: Extra,
}

impl Style {
    pub fn is_empty(&self) -> bool {
        *self == Style::default()
    }
}

/// 図形の種類（MVP で描けるもの）。
pub const ENTITY_KINDS: &[&str] = &["line", "polyline", "rect", "circle", "arc", "ellipse", "polygon", "path"];

/// パスの部分パス（`type: "path"` の `paths` の 1 つ）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SubPath {
    #[serde(default, skip_serializing_if = "is_default")]
    pub closed: bool,
    pub nodes: Vec<Node>,
    /// 知らない項目（そのまま残す）。
    #[serde(flatten, default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: Extra,
}

/// パスの節点。`ix, iy` は入ってくる側、`ox, oy` は出ていく側の制御点（ベジェ曲線の取っ手、絶対座標）。
/// 前後の節点のどちらかに取っ手があれば、その区間は 3 次ベジェ曲線、どちらにもなければ直線。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub x: Num,
    pub y: Num,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ix: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iy: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ox: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oy: Option<Num>,
    /// 知らない項目（そのまま残す）。
    #[serde(flatten, default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: Extra,
}

impl Node {
    pub fn new(x: f64, y: f64) -> Node {
        Node { x: Num::Lit(x), y: Num::Lit(y), ix: None, iy: None, ox: None, oy: None, extra: Extra::new() }
    }
    /// 節点の項目（`x` `y` `ix` `iy` `ox` `oy`）。
    pub fn get(&self, k: &str) -> Option<&Num> {
        match k {
            "x" => Some(&self.x),
            "y" => Some(&self.y),
            "ix" => self.ix.as_ref(),
            "iy" => self.iy.as_ref(),
            "ox" => self.ox.as_ref(),
            "oy" => self.oy.as_ref(),
            _ => None,
        }
    }
    fn slot(&mut self, k: &str) -> Option<&mut Option<Num>> {
        match k {
            "ix" => Some(&mut self.ix),
            "iy" => Some(&mut self.iy),
            "ox" => Some(&mut self.ox),
            "oy" => Some(&mut self.oy),
            _ => None,
        }
    }
}

/// `paths.{部分パス}.{節点}.{項目}` を分ける。
pub fn parse_path_key(key: &str) -> Option<(usize, usize, &str)> {
    let rest = key.strip_prefix("paths.")?;
    let mut it = rest.splitn(3, '.');
    let s = it.next()?.parse().ok()?;
    let n = it.next()?.parse().ok()?;
    let k = it.next()?;
    matches!(k, "x" | "y" | "ix" | "iy" | "ox" | "oy").then_some((s, n, k))
}

/// よく使う形（id, 表示名）。どれも一般の図形（円弧・正多角形）の設定で表す。
pub const SHAPE_PRESETS: &[(&str, &str)] = &[
    ("semicircle", "半円（円弧 + chord）"),
    ("pie", "扇形（円弧 + pie）"),
    ("triangle", "正三角形（正多角形）"),
    ("star", "星（正多角形 + inner）"),
];

/// 円弧の閉じ方（`close`）。
pub const ARC_CLOSE_KINDS: &[&str] = &["open", "chord", "pie"];

/// 図形。種類ごとに使う寸法の項目が決まる（[`Entity::field_keys`]）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Entity {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cx: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cy: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x1: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y1: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x2: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y2: Option<Num>,
    /// 円弧の開始角・終了角（度。右が 0、時計回りが正）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Num>,
    /// 楕円の横・縦の半径。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rx: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ry: Option<Num>,
    /// 正多角形・星の頂点の数（3 以上）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sides: Option<Num>,
    /// 正多角形・星の向き（度。最初の頂点の角度。既定 -90 = 真上）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<Num>,
    /// 星の内側の半径（あると星になる）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner: Option<Num>,
    /// 角丸の半径（折れ線・多角形）。矩形の `r` と同じ考え方。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<Num>,
    /// 角ごとの角丸の半径（折れ線。i 番目は points の i 番目の角。書いてある角は `round` より優先）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rounds: Option<Vec<Num>>,
    /// トリム: 線の長さの割合 0〜1 で、描く範囲の始まりと終わり（直線・開いた折れ線・円弧）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim_start: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim_end: Option<Num>,
    /// 円弧の閉じ方: `open`（既定）・`chord`（弓形、180° で半円）・`pie`（扇形）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<[Num; 2]>>,
    /// パス（`type: "path"`）の部分パス。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<SubPath>>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub closed: bool,
    #[serde(default, skip_serializing_if = "Style::is_empty")]
    pub style: Style,
    /// 作図補助線（編集画面だけに表示し、書き出さない）。
    #[serde(default, skip_serializing_if = "is_default")]
    pub construction: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub hidden: bool,
    /// 拘束ソルバーに動かさせない項目（例: `["x", "y"]`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lock: Vec<String>,
    /// 知らない項目（そのまま残す）。
    #[serde(flatten, default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: Extra,
}

impl Entity {
    /// 種類ごとの寸法の項目（必須, 既定値）。
    pub fn scalar_schema(kind: &str) -> &'static [(&'static str, Option<f64>)] {
        match kind {
            "line" => &[("x1", None), ("y1", None), ("x2", None), ("y2", None)],
            "rect" => &[
                ("x", None),
                ("y", None),
                ("w", None),
                ("h", None),
                ("r", Some(0.0)),
            ],
            "circle" => &[("cx", None), ("cy", None), ("r", None)],
            "arc" => &[
                ("cx", None),
                ("cy", None),
                ("r", None),
                ("start", None),
                ("end", None),
            ],
            "ellipse" => &[("cx", None), ("cy", None), ("rx", None), ("ry", None)],
            "polygon" => &[
                ("cx", None),
                ("cy", None),
                ("r", None),
                ("sides", None),
                ("rotation", Some(-90.0)),
            ],
            _ => &[],
        }
    }

    /// 編集できる寸法の項目名（polyline は `points.0.x` の形）。
    pub fn field_keys(&self) -> Vec<String> {
        if self.kind == "path" {
            let mut v = Vec::new();
            for (s, sp) in self.paths.iter().flatten().enumerate() {
                for (n, node) in sp.nodes.iter().enumerate() {
                    for k in ["x", "y", "ix", "iy", "ox", "oy"] {
                        if node.get(k).is_some() {
                            v.push(format!("paths.{s}.{n}.{k}"));
                        }
                    }
                }
            }
            // パスも、書かれている追加の寸法（トリム）は並べる
            for (k, _, _) in Self::optional_schema(&self.kind) {
                if self.field(k).is_some() {
                    v.push(k.to_string());
                }
            }
            return v;
        }
        let mut v: Vec<String> = if self.kind == "polyline" {
            let n = self.points.as_ref().map_or(0, Vec::len);
            let mut v = Vec::with_capacity(n * 2);
            for i in 0..n {
                v.push(format!("points.{i}.x"));
                v.push(format!("points.{i}.y"));
            }
            v
        } else {
            Self::scalar_schema(&self.kind)
                .iter()
                .map(|(k, _)| k.to_string())
                .collect()
        };
        if self.kind == "polyline" {
            for i in 0..self.rounds.as_ref().map_or(0, Vec::len) {
                v.push(format!("rounds.{i}"));
            }
        }
        // 追加の寸法は、書かれているものだけ
        for (k, _, _) in Self::optional_schema(&self.kind) {
            if self.field(k).is_some() {
                v.push(k.to_string());
            }
        }
        v
    }

    /// 種類ごとの追加の寸法（項目, 既定値, 説明）。書いたときだけ効く。
    pub fn optional_schema(kind: &str) -> &'static [(&'static str, f64, &'static str)] {
        match kind {
            "line" | "arc" => &[("trim_start", 0.0, "トリムの始まり（0〜1）"), ("trim_end", 1.0, "トリムの終わり（0〜1）")],
            "polyline" => &[
                ("round", 0.0, "角丸の半径"),
                ("trim_start", 0.0, "トリムの始まり（0〜1。閉じた折れ線は最初の点から）"),
                ("trim_end", 1.0, "トリムの終わり（0〜1）"),
            ],
            "polygon" => &[
                ("inner", 0.0, "星の内側の半径"),
                ("round", 0.0, "角丸の半径"),
                ("trim_start", 0.0, "トリムの始まり（0〜1、最初の頂点から時計回り）"),
                ("trim_end", 1.0, "トリムの終わり（0〜1）"),
            ],
            "ellipse" => &[
                ("start", 0.0, "楕円の円弧: 開始角"),
                ("end", 360.0, "楕円の円弧: 終了角"),
                ("trim_start", 0.0, "トリムの始まり（0〜1、右から時計回り）"),
                ("trim_end", 1.0, "トリムの終わり（0〜1）"),
            ],
            "circle" => &[("trim_start", 0.0, "トリムの始まり（0〜1、右から時計回り）"), ("trim_end", 1.0, "トリムの終わり（0〜1）")],
            "rect" => &[("trim_start", 0.0, "トリムの始まり（0〜1、左上から時計回り）"), ("trim_end", 1.0, "トリムの終わり（0〜1）")],
            "path" => &[("trim_start", 0.0, "トリムの始まり（0〜1、最初の節点から）"), ("trim_end", 1.0, "トリムの終わり（0〜1）")],
            _ => &[],
        }
    }

    pub fn field(&self, key: &str) -> Option<&Num> {
        if let Some((s, n, k)) = parse_path_key(key) {
            return self.paths.as_ref()?.get(s)?.nodes.get(n)?.get(k);
        }
        if let Some(i) = key.strip_prefix("rounds.").and_then(|i| i.parse::<usize>().ok()) {
            return self.rounds.as_ref()?.get(i);
        }
        if let Some(rest) = key.strip_prefix("points.") {
            let (i, axis) = rest.split_once('.')?;
            let i: usize = i.parse().ok()?;
            let p = self.points.as_ref()?.get(i)?;
            return match axis {
                "x" => Some(&p[0]),
                "y" => Some(&p[1]),
                _ => None,
            };
        }
        match key {
            "x" => self.x.as_ref(),
            "y" => self.y.as_ref(),
            "w" => self.w.as_ref(),
            "h" => self.h.as_ref(),
            "cx" => self.cx.as_ref(),
            "cy" => self.cy.as_ref(),
            "r" => self.r.as_ref(),
            "x1" => self.x1.as_ref(),
            "y1" => self.y1.as_ref(),
            "x2" => self.x2.as_ref(),
            "y2" => self.y2.as_ref(),
            "start" => self.start.as_ref(),
            "end" => self.end.as_ref(),
            "rx" => self.rx.as_ref(),
            "ry" => self.ry.as_ref(),
            "sides" => self.sides.as_ref(),
            "rotation" => self.rotation.as_ref(),
            "inner" => self.inner.as_ref(),
            "round" => self.round.as_ref(),
            "trim_start" => self.trim_start.as_ref(),
            "trim_end" => self.trim_end.as_ref(),
            _ => None,
        }
    }

    /// 追加の寸法（[`Entity::optional_schema`]）を消して既定に戻す。
    pub fn clear_optional(&mut self, key: &str) {
        if !Self::optional_schema(&self.kind).iter().any(|(k, _, _)| *k == key) {
            return;
        }
        let slot = match key {
            "inner" => &mut self.inner,
            "round" => &mut self.round,
            "trim_start" => &mut self.trim_start,
            "trim_end" => &mut self.trim_end,
            "start" => &mut self.start,
            "end" => &mut self.end,
            _ => return,
        };
        *slot = None;
    }

    /// 項目へ値を書く。書けた（その項目がある）なら true。
    pub fn set_field(&mut self, key: &str, value: Num) -> bool {
        if let Some((s, n, k)) = parse_path_key(key) {
            let Some(node) = self.paths.as_mut().and_then(|p| p.get_mut(s)).and_then(|sp| sp.nodes.get_mut(n)) else {
                return false;
            };
            match k {
                "x" => node.x = value,
                "y" => node.y = value,
                _ => match node.slot(k) {
                    Some(slot) => *slot = Some(value),
                    None => return false,
                },
            }
            return true;
        }
        if let Some(i) = key.strip_prefix("rounds.").and_then(|i| i.parse::<usize>().ok()) {
            return match self.rounds.as_mut().and_then(|r| r.get_mut(i)) {
                Some(slot) => {
                    *slot = value;
                    true
                }
                None => false,
            };
        }
        if let Some(rest) = key.strip_prefix("points.") {
            let Some((i, axis)) = rest.split_once('.') else {
                return false;
            };
            let Ok(i) = i.parse::<usize>() else {
                return false;
            };
            let Some(p) = self.points.as_mut().and_then(|p| p.get_mut(i)) else {
                return false;
            };
            match axis {
                "x" => p[0] = value,
                "y" => p[1] = value,
                _ => return false,
            }
            return true;
        }
        let slot = match key {
            "x" => &mut self.x,
            "y" => &mut self.y,
            "w" => &mut self.w,
            "h" => &mut self.h,
            "cx" => &mut self.cx,
            "cy" => &mut self.cy,
            "r" => &mut self.r,
            "x1" => &mut self.x1,
            "y1" => &mut self.y1,
            "x2" => &mut self.x2,
            "y2" => &mut self.y2,
            "start" => &mut self.start,
            "end" => &mut self.end,
            "rx" => &mut self.rx,
            "ry" => &mut self.ry,
            "sides" => &mut self.sides,
            "rotation" => &mut self.rotation,
            "inner" => &mut self.inner,
            "round" => &mut self.round,
            "trim_start" => &mut self.trim_start,
            "trim_end" => &mut self.trim_end,
            _ => return false,
        };
        *slot = Some(value);
        true
    }

    /// よく使う形を、一般の図形の設定で作る（「図形を追加」用）。種類は [`SHAPE_PRESETS`]。
    pub fn new_preset(preset: &str, id: String) -> Option<Entity> {
        let mut e = match preset {
            "semicircle" | "pie" => {
                let mut e = Entity::new_default("arc", id);
                if preset == "pie" {
                    e.start = Some(Num::Lit(-90.0));
                    e.end = Some(Num::Lit(0.0));
                }
                e.close = Some(if preset == "pie" { "pie" } else { "chord" }.into());
                e
            }
            "triangle" => {
                let mut e = Entity::new_default("polygon", id);
                e.sides = Some(Num::Lit(3.0));
                e
            }
            "star" => {
                let mut e = Entity::new_default("polygon", id);
                e.sides = Some(Num::Lit(5.0));
                e.inner = Some(Num::Lit(4.0));
                e
            }
            _ => return None,
        };
        if matches!(preset, "semicircle" | "pie" | "triangle" | "star") {
            e.style.fill = Some("currentColor".into());
            e.style.stroke = Some("none".into());
        }
        Some(e)
    }

    /// 既定の寸法で新しい図形を作る（「図形を追加」用）。
    pub fn new_default(kind: &str, id: String) -> Entity {
        let mut e = Entity {
            id,
            kind: kind.to_string(),
            ..Entity::default()
        };
        match kind {
            "line" => {
                e.x1 = Some(Num::Lit(6.0));
                e.y1 = Some(Num::Lit(6.0));
                e.x2 = Some(Num::Lit(18.0));
                e.y2 = Some(Num::Lit(18.0));
            }
            "rect" => {
                e.x = Some(Num::Lit(6.0));
                e.y = Some(Num::Lit(6.0));
                e.w = Some(Num::Lit(12.0));
                e.h = Some(Num::Lit(12.0));
                e.r = Some(Num::Lit(2.0));
            }
            "circle" => {
                e.cx = Some(Num::Lit(12.0));
                e.cy = Some(Num::Lit(12.0));
                e.r = Some(Num::Lit(6.0));
            }
            "arc" => {
                e.cx = Some(Num::Lit(12.0));
                e.cy = Some(Num::Lit(12.0));
                e.r = Some(Num::Lit(6.0));
                e.start = Some(Num::Lit(180.0));
                e.end = Some(Num::Lit(360.0));
            }
            "ellipse" => {
                e.cx = Some(Num::Lit(12.0));
                e.cy = Some(Num::Lit(12.0));
                e.rx = Some(Num::Lit(8.0));
                e.ry = Some(Num::Lit(5.0));
            }
            "polygon" => {
                e.cx = Some(Num::Lit(12.0));
                e.cy = Some(Num::Lit(12.0));
                e.r = Some(Num::Lit(8.0));
                e.sides = Some(Num::Lit(6.0));
            }
            "polyline" => {
                e.points = Some(vec![
                    [Num::Lit(6.0), Num::Lit(16.0)],
                    [Num::Lit(12.0), Num::Lit(8.0)],
                    [Num::Lit(18.0), Num::Lit(16.0)],
                ]);
            }
            "path" => {
                // 葉の形: 2 つの節点を、取っ手のある曲線でつなぐ
                let mut a = Node::new(6.0, 18.0);
                (a.ix, a.iy, a.ox, a.oy) = (Some(Num::Lit(14.0)), Some(Num::Lit(18.0)), Some(Num::Lit(6.0)), Some(Num::Lit(10.0)));
                let mut b = Node::new(18.0, 6.0);
                (b.ix, b.iy, b.ox, b.oy) = (Some(Num::Lit(10.0)), Some(Num::Lit(6.0)), Some(Num::Lit(18.0)), Some(Num::Lit(14.0)));
                e.paths = Some(vec![SubPath { closed: true, nodes: vec![a, b], extra: Extra::new() }]);
            }
            _ => {}
        }
        e
    }
}

/// 拘束の種類（MVP で判定できるもの）。
pub const CONSTRAINT_KINDS: &[&str] = &[
    "horizontal",
    "vertical",
    "coincident",
    "concentric",
    "symmetric",
    "equal",
    "distance",
    "angle",
    "parallel",
    "perpendicular",
    "tangent",
    "point_on",
];

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Constraint {
    #[serde(rename = "type")]
    pub kind: String,
    /// 参照（`図形id` / `図形id.点名` / `図形id.属性`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Num>,
    /// symmetric の軸（`vertical` = 縦の線 x=at、`horizontal` = 横の線 y=at）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Num>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// 知らない項目（そのまま残す）。
    #[serde(flatten, default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: Extra,
}

/// モディファイアの種類（MVP で生成できるもの）。
pub const MODIFIER_KINDS: &[&str] = &["mirror", "rotate_array", "linear_array", "subtract", "intersect", "offset"];

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Modifier {
    #[serde(rename = "type")]
    pub kind: String,
    /// 対象の図形 id。
    #[serde(default)]
    pub entities: Vec<String>,
    /// mirror の軸（`vertical` = 左右反転 x=at、`horizontal` = 上下反転 y=at）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Num>,
    /// rotate_array / linear_array の個数（元を含む）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<Num>,
    /// linear_array の 1 個ごとのずれ（横・縦。省略時は 0）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dx: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dy: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cx: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cy: Option<Num>,
    /// rotate_array の 1 個ごとの角度（度）。省略時は 360 / count。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<Num>,
    /// subtract / intersect で使う「型」の図形 id（ここに挙げた図形の覆う範囲で切る）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cutters: Vec<String>,
    /// subtract / intersect: 型の範囲を外側へ広げる量（すき間）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<Num>,
    /// subtract / intersect: true なら型の図形も描く（既定は描かない）。
    /// offset: false なら元の図形を描かず、広げた形だけにする（既定は描く）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep: Option<bool>,
    /// offset: 広げる量（負なら内へ縮める。式可）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<Num>,
    /// offset: 角の形（`round` = 丸く（既定）、`miter` = とがらせる。とがりすぎる角は面取り）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join: Option<String>,
    /// 知らない項目（そのまま残す）。
    #[serde(flatten, default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: Extra,
}

/// このアプリの知らない項目（新しい版のアプリが足した項目など）。読んだまま持ち、保存でそのまま書き戻す。
pub type Extra = std::collections::BTreeMap<String, serde_json::Value>;

pub const RECIPE_FORMAT: &str = "vector-mon/recipe";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    #[serde(default = "Recipe::default_format")]
    pub format: String,
    #[serde(default = "Recipe::default_version")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub canvas: Canvas,
    #[serde(default)]
    pub parameters: Params,
    /// 名前付きの色（パレット）。stroke / fill / background で `$名前` と書いて使う。
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub colors: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub style: Style,
    #[serde(default)]
    pub entities: Vec<Entity>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<Constraint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<Modifier>,
    /// 知らない項目（そのまま残す）。
    #[serde(flatten, default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: Extra,
}

impl Default for Recipe {
    fn default() -> Self {
        Recipe {
            format: Self::default_format(),
            version: Self::default_version(),
            name: String::new(),
            canvas: Canvas { padding: Num::Expr("$padding".into()), ..Canvas::default() },
            parameters: Params(vec![
                Param {
                    name: "stroke_width".into(),
                    value: Num::Lit(2.0),
                    min: Some(0.5),
                    max: Some(4.0),
                    step: Some(0.25),
                    group: None,
                },
                Param {
                    name: "padding".into(),
                    value: Num::Lit(2.0),
                    min: Some(0.0),
                    max: Some(6.0),
                    step: Some(0.5),
                    group: None,
                },
            ]),
            style: Style {
                stroke: Some("currentColor".into()),
                fill: Some("none".into()),
                stroke_width: Some(Num::Expr("$stroke_width".into())),
                cap: Some("round".into()),
                join: Some("round".into()),
                opacity: None,
                extra: Extra::new(),
            },
            colors: Default::default(),
            entities: Vec::new(),
            constraints: Vec::new(),
            modifiers: Vec::new(),
            extra: Extra::new(),
        }
    }
}

impl Recipe {
    fn default_format() -> String {
        RECIPE_FORMAT.to_string()
    }
    fn default_version() -> u32 {
        1
    }

    /// このアプリの知らない項目の一覧（`項目` や `図形の id.項目`）。保存ではそのまま書き戻す。
    pub fn unknown_fields(&self) -> Vec<String> {
        let mut v: Vec<String> = self.extra.keys().cloned().collect();
        v.extend(self.canvas.extra.keys().map(|k| format!("canvas.{k}")));
        v.extend(self.style.extra.keys().map(|k| format!("style.{k}")));
        for e in &self.entities {
            v.extend(e.extra.keys().map(|k| format!("{}.{k}", e.id)));
            v.extend(e.style.extra.keys().map(|k| format!("{}.style.{k}", e.id)));
            for (s, sp) in e.paths.iter().flatten().enumerate() {
                v.extend(sp.extra.keys().map(|k| format!("{}.paths.{s}.{k}", e.id)));
                for (n, node) in sp.nodes.iter().enumerate() {
                    v.extend(node.extra.keys().map(|k| format!("{}.paths.{s}.{n}.{k}", e.id)));
                }
            }
        }
        for (i, c) in self.constraints.iter().enumerate() {
            v.extend(c.extra.keys().map(|k| format!("拘束 {}.{k}", i + 1)));
        }
        for (i, m) in self.modifiers.iter().enumerate() {
            v.extend(m.extra.keys().map(|k| format!("モディファイア {}.{k}", i + 1)));
        }
        v
    }

    pub fn from_json_str(s: &str) -> Result<Recipe, String> {
        // メモ帳などが付ける先頭の目印（BOM）は読み飛ばす
        let r: Recipe = serde_json::from_str(s.trim_start_matches('\u{feff}')).map_err(|e| format!("レシピの JSON を読めません: {e}"))?;
        if r.version > 1 {
            return Err(format!(
                "レシピの版 {} はこのアプリより新しいため読めません（対応: 1）",
                r.version
            ));
        }
        Ok(r)
    }

    /// チャット AI の返答のように、説明文やコードブロックに囲まれた JSON からも読む。
    ///
    /// 候補は「コードブロックの中身 → 全文 → 最初の `{` から最後の `}` まで」の順に試す（Grid-Mon と同じ方式）。
    pub fn from_ai_text(text: &str) -> Result<Recipe, String> {
        let text = text.trim_start_matches('\u{feff}');
        let mut candidates: Vec<&str> = Vec::new();
        let mut rest = text;
        while let Some(start) = rest.find("```") {
            let after = &rest[start + 3..];
            let body_start = after.find('\n').map_or(after.len(), |i| i + 1);
            let body = &after[body_start..];
            let Some(end) = body.find("```") else {
                candidates.push(body);
                break;
            };
            candidates.push(&body[..end]);
            rest = &body[end + 3..];
        }
        candidates.push(text);
        if let (Some(a), Some(b)) = (text.find('{'), text.rfind('}'))
            && a < b
        {
            candidates.push(&text[a..=b]);
        }
        let mut first_error: Option<String> = None;
        for c in candidates {
            let c = c.trim();
            if c.is_empty() {
                continue;
            }
            match Self::from_json_str(c) {
                Ok(r) => return Ok(r),
                Err(e) => {
                    if first_error.is_none() && c.starts_with('{') {
                        first_error = Some(e);
                    }
                }
            }
        }
        Err(first_error.unwrap_or_else(|| "レシピの JSON が見つかりません".to_string()))
    }

    pub fn to_json_pretty(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }

    pub fn entity_index(&self, id: &str) -> Option<usize> {
        self.entities.iter().position(|e| e.id == id)
    }

    /// 使われていない図形 id を作る（`kind1`, `kind2`, ...）。
    pub fn fresh_id(&self, base: &str) -> String {
        (1..)
            .map(|i| format!("{base}{i}"))
            .find(|id| self.entity_index(id).is_none())
            .unwrap_or_else(|| base.to_string())
    }

    /// レシピ中のすべての式（文字列の値）に `f` を適用する。
    pub fn for_each_expr_mut(&mut self, mut f: impl FnMut(&mut String)) {
        let mut visit = |n: &mut Num| {
            if let Num::Expr(s) = n {
                f(s);
            }
        };
        for n in [&mut self.canvas.width, &mut self.canvas.height, &mut self.canvas.padding] {
            visit(n);
        }
        for p in &mut self.parameters.0 {
            visit(&mut p.value);
        }
        if let Some(n) = self.style.stroke_width.as_mut() {
            visit(n);
        }
        if let Some(n) = self.style.opacity.as_mut() {
            visit(n);
        }
        for e in &mut self.entities {
            for key in e.field_keys() {
                if let Some(mut n) = e.field(&key).cloned() {
                    visit(&mut n);
                    e.set_field(&key, n);
                }
            }
            if let Some(n) = e.style.stroke_width.as_mut() {
                visit(n);
            }
            if let Some(n) = e.style.opacity.as_mut() {
                visit(n);
            }
        }
        for c in &mut self.constraints {
            for n in [c.value.as_mut(), c.at.as_mut()].into_iter().flatten() {
                visit(n);
            }
        }
        for m in &mut self.modifiers {
            for n in [
                m.at.as_mut(),
                m.count.as_mut(),
                m.dx.as_mut(),
                m.dy.as_mut(),
                m.cx.as_mut(),
                m.cy.as_mut(),
                m.step.as_mut(),
                m.gap.as_mut(),
                m.amount.as_mut(),
            ]
                .into_iter()
                .flatten()
            {
                visit(n);
            }
        }
    }

    /// 図形の id を変え、式（`@old.`）・拘束（`old` / `old.点`）・モディファイアの参照も書き換える。
    /// 書き換えた参照の数を返す。新しい id が使われていれば何もしない（None）。
    pub fn rename_entity(&mut self, old: &str, new: &str) -> Option<usize> {
        if old == new || new.is_empty() || self.entity_index(new).is_some() {
            return None;
        }
        let i = self.entity_index(old)?;
        self.entities[i].id = new.to_string();
        let mut count = 0;
        let pat = format!("@{old}.");
        let rep = format!("@{new}.");
        self.for_each_expr_mut(|s| {
            // `@old.` の直前が英数字でないこと（`@xold.` を誤って置換しない）は '@' で保証される
            let n = s.matches(&pat).count();
            if n > 0 {
                *s = s.replace(&pat, &rep);
                count += n;
            }
        });
        let fix = |r: &mut Option<String>, count: &mut usize| {
            if let Some(s) = r {
                if s == old {
                    *s = new.to_string();
                    *count += 1;
                } else if let Some(rest) = s.strip_prefix(&format!("{old}.")) {
                    *s = format!("{new}.{rest}");
                    *count += 1;
                }
            }
        };
        for c in &mut self.constraints {
            fix(&mut c.a, &mut count);
            fix(&mut c.b, &mut count);
        }
        for m in &mut self.modifiers {
            for id in &mut m.entities {
                if id == old {
                    *id = new.to_string();
                    count += 1;
                }
            }
            for id in &mut m.cutters {
                if id == old {
                    *id = new.to_string();
                    count += 1;
                }
            }
        }
        Some(count)
    }

    /// パラメータの名前を変え、式の `$old` もすべて書き換える（`$old2` などは別の名前として残す）。
    /// 書き換えた参照の数を返す。名前が不正・使用中なら None。
    pub fn rename_param(&mut self, old: &str, new: &str) -> Option<usize> {
        let valid = !new.is_empty() && new.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if old == new || !valid || self.parameters.get(new).is_some() {
            return None;
        }
        self.parameters.get_mut(old)?.name = new.to_string();
        let mut count = 0;
        self.for_each_expr_mut(|s| {
            let (out, n) = replace_param_ref(s, old, new);
            if n > 0 {
                *s = out;
                count += n;
            }
        });
        Some(count)
    }

    /// 図形 id を参照している箇所の数（式・拘束・モディファイア）。
    pub fn reference_count(&self, id: &str) -> usize {
        let mut probe = self.clone();
        let tmp = "__vmon_probe__";
        probe.entity_index(id).map_or(0, |_| probe.rename_entity(id, tmp).unwrap_or(0))
    }

    /// 図形を消す。モディファイアの対象と型からも外し、対象か型がなくなったモディファイアは一緒に消す。
    pub fn remove_entities(&mut self, sel: &[usize]) -> Removed {
        let gone = |i: usize| sel.contains(&i);
        // 同じ id の図形が残るなら、その id への参照は生きている
        let left: std::collections::HashSet<&str> = self.entities.iter().enumerate().filter(|(i, _)| !gone(*i)).map(|(_, e)| e.id.as_str()).collect();
        let ids: std::collections::BTreeSet<String> =
            self.entities.iter().enumerate().filter(|(i, e)| gone(*i) && !left.contains(e.id.as_str())).map(|(_, e)| e.id.clone()).collect();
        // `entities` を省いた切り抜きの対象（型より前の図形）が残るか
        let implicit = |m: &Modifier, skip: bool| {
            let last = self.entities.iter().rposition(|e| m.cutters.contains(&e.id)).unwrap_or(0);
            self.entities.iter().enumerate().take(last).any(|(i, e)| !(skip && gone(i)) && !m.cutters.contains(&e.id))
        };
        let before = self.modifiers.len();
        let mut kept = Vec::with_capacity(before);
        for m in &self.modifiers {
            let mut n = m.clone();
            n.entities.retain(|id| !ids.contains(id));
            n.cutters.retain(|id| !ids.contains(id));
            let emptied = (n.entities.is_empty() && !m.entities.is_empty()) || (n.cutters.is_empty() && !m.cutters.is_empty());
            let no_target = m.entities.is_empty() && !m.cutters.is_empty() && implicit(m, false) && !implicit(m, true);
            if !emptied && !no_target {
                kept.push(n);
            }
        }
        self.modifiers = kept;
        let modifiers = before - self.modifiers.len();
        // 残った式・拘束からの参照を数える（一緒に消す図形どうしの参照は数えない）
        let mut probe = self.clone();
        for (_, e) in probe.entities.iter_mut().enumerate().filter(|(i, _)| gone(*i)) {
            *e = Entity { id: std::mem::take(&mut e.id), ..Default::default() };
        }
        let broken_refs = ids.iter().map(|id| probe.reference_count(id)).sum();
        let mut i = 0;
        self.entities.retain(|_| {
            i += 1;
            !gone(i - 1)
        });
        Removed { modifiers, broken_refs }
    }
}

/// 図形を消した結果。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Removed {
    /// 一緒に消したモディファイアの数。
    pub modifiers: usize,
    /// 消した図形を指したまま残る、式と拘束の数。
    pub broken_refs: usize,
}

/// 式の中の `$old` を `$new` に置き換える（後ろに名前の文字が続くものは別の名前なので残す）。
pub fn replace_param_ref(s: &str, old: &str, new: &str) -> (String, usize) {
    let pat = format!("${old}");
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    let mut n = 0;
    while let Some(pos) = rest.find(&pat) {
        let after = &rest[pos + pat.len()..];
        let continues = after.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        out.push_str(&rest[..pos]);
        if continues {
            out.push_str(&pat);
        } else {
            out.push('$');
            out.push_str(new);
            n += 1;
        }
        rest = after;
    }
    out.push_str(rest);
    (out, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_keep_order_and_forms() {
        let r = Recipe::from_json_str(
            r#"{"parameters": {"z": 1, "a": "$z * 2", "m": {"value": 3, "min": 0, "max": 5}}, "entities": []}"#,
        )
        .unwrap();
        let names: Vec<&str> = r.parameters.0.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["z", "a", "m"]);
        assert_eq!(r.parameters.0[1].value, Num::Expr("$z * 2".into()));
        assert_eq!(r.parameters.0[2].max, Some(5.0));
        let back = Recipe::from_json_str(&r.to_json_pretty()).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn ai_text_with_code_block() {
        let text = "こちらです。\n```json\n{\"name\": \"x\", \"entities\": []}\n```\nどうぞ";
        assert_eq!(Recipe::from_ai_text(text).unwrap().name, "x");
    }

    #[test]
    fn integers_are_written_without_fraction() {
        let json = Recipe::default().to_json_pretty();
        assert!(json.contains("\"width\": 24,"), "{json}");
        assert!(json.contains("\"step\": 0.25"), "{json}");
        assert!(!json.contains("24.0"));
    }

    #[test]
    fn fmt_num_is_short() {
        assert_eq!(fmt_num(2.0), "2");
        assert_eq!(fmt_num(2.50001), "2.5");
        assert_eq!(fmt_num(-0.00001), "0");
        assert_eq!(fmt_num(1.0 / 3.0), "0.3333");
    }
}
