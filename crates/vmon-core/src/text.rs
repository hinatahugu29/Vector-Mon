//! 文字をパスにする: フォント（TrueType / OpenType、.ttc は最初のフォント）の字形の輪郭を読み、
//! パスの図形（`type: "path"`、塗り）にする。読み取りは ttf-parser（MIT OR Apache-2.0）。
//!
//! 文字としては残さない（あとから打ち直せない）。字詰めはフォントの kern 表（古い形式の、字の組ごとの詰め）だけを使い、
//! GPOS の字詰め・合字・縦書き・右から左の文字は扱わない。
//! 2 次ベジェ曲線（TrueType）は 3 次に直す。フォントの使用条件（輪郭にして配ってよいか）はフォントごとに違う。

use crate::geom::{P, p};
use crate::recipe::{Entity, Node, Num, SubPath};

/// 節点（位置・入る側・出る側の取っ手）を並べた輪郭と、閉じているか。
type Contour = (Vec<(P, Option<P>, Option<P>)>, bool);

/// 文字をパスにした結果。
pub struct TextPath {
    pub entity: Entity,
    /// フォントに字形がなかった文字（重ねずに数えたもの）。
    pub missing: Vec<char>,
    /// 1 行の高さ（ascender − descender + line_gap、キャンバスの単位）。
    pub line_height: f64,
    /// フォントに kern 表があるか（ないときは字詰めをしていない）。
    pub has_kern: bool,
    /// kern 表で詰めた（または空けた）字の組の数。
    pub kerned: usize,
}

/// kern 表の、横書きの字の組の詰め（フォントの単位。負なら詰める）。表がなければ None。
fn pair_kerning(face: &ttf_parser::Face, left: ttf_parser::GlyphId, right: ttf_parser::GlyphId) -> Option<i32> {
    let kern = face.tables().kern?;
    let v: i32 = kern
        .subtables
        .into_iter()
        .filter(|s| s.horizontal && !s.variable && !s.has_cross_stream)
        .filter_map(|s| s.glyphs_kerning(left, right))
        .map(i32::from)
        .sum();
    Some(v)
}

/// 字形の輪郭を集める（座標はフォントの単位から、キャンバスへ写して入れる）。
struct Builder<'a> {
    map: &'a dyn Fn(f32, f32) -> P,
    subs: Vec<Contour>,
}

impl Builder<'_> {
    fn last(&mut self) -> Option<&mut (P, Option<P>, Option<P>)> {
        self.subs.last_mut().and_then(|s| s.0.last_mut())
    }
}

impl ttf_parser::OutlineBuilder for Builder<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let q = (self.map)(x, y);
        self.subs.push((vec![(q, None, None)], false));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let q = (self.map)(x, y);
        if let Some(s) = self.subs.last_mut() {
            s.0.push((q, None, None));
        }
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        // 2 次を 3 次に直す
        let (c, end) = ((self.map)(x1, y1), (self.map)(x, y));
        let Some(start) = self.last().map(|n| n.0) else { return };
        let c1 = start.add(c.sub(start).scale(2.0 / 3.0));
        let c2 = end.add(c.sub(end).scale(2.0 / 3.0));
        if let Some(l) = self.last() {
            l.2 = Some(c1);
        }
        if let Some(s) = self.subs.last_mut() {
            s.0.push((end, Some(c2), None));
        }
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (c1, c2, end) = ((self.map)(x1, y1), (self.map)(x2, y2), (self.map)(x, y));
        if let Some(l) = self.last() {
            l.2 = Some(c1);
        }
        if let Some(s) = self.subs.last_mut() {
            s.0.push((end, Some(c2), None));
        }
    }
    fn close(&mut self) {
        if let Some((nodes, closed)) = self.subs.last_mut() {
            *closed = true;
            // 最後の節点が始まりと重なれば 1 つに（入る側の取っ手は始まりの節点へ移す）
            if nodes.len() > 1 && nodes[0].0.dist(nodes[nodes.len() - 1].0) < 1e-9 {
                let last = nodes.pop().unwrap();
                nodes[0].1 = last.1;
            }
        }
    }
}

fn lit(v: f64) -> Num {
    Num::lit(v)
}

/// `text` を、左端 `x`・1 行目のベースライン `y`・大きさ `size`（1 em の高さ、キャンバスの単位）でパスにする。
/// 改行で次の行へ進む。`font` はフォントファイルの中身。`kerning` なら kern 表で字の組を詰める。
pub fn text_to_path(font: &[u8], text: &str, x: f64, y: f64, size: f64, kerning: bool, id: String) -> Result<TextPath, String> {
    let face = ttf_parser::Face::parse(font, 0).map_err(|e| format!("フォントを読めません: {e}"))?;
    if size <= 0.0 {
        return Err("大きさは 0 より大きくしてください".into());
    }
    let upm = face.units_per_em() as f64;
    let k = size / upm;
    let line_height = (face.ascender() as f64 - face.descender() as f64 + face.line_gap() as f64) * k;
    let mut subs: Vec<Contour> = Vec::new();
    let mut missing: Vec<char> = Vec::new();
    let (mut pen_x, mut base_y) = (x, y);
    let has_kern = face.tables().kern.is_some();
    let mut kerned = 0;
    // 同じ行の前の字形（字詰めの組の左側）
    let mut prev: Option<ttf_parser::GlyphId> = None;
    for ch in text.chars() {
        if ch == '\n' {
            pen_x = x;
            base_y += line_height;
            prev = None;
            continue;
        }
        if ch == '\r' {
            continue;
        }
        let Some(gid) = face.glyph_index(ch) else {
            if !ch.is_whitespace() && !missing.contains(&ch) {
                missing.push(ch);
            }
            // 字形がない文字は、空白の幅だけ進める
            pen_x += size * 0.5;
            prev = None;
            continue;
        };
        if kerning
            && let Some(l) = prev
            && let Some(kv) = pair_kerning(&face, l, gid)
            && kv != 0
        {
            pen_x += kv as f64 * k;
            kerned += 1;
        }
        prev = Some(gid);
        let (ox, oy) = (pen_x, base_y);
        // フォントは y が上向きなので、反転してキャンバスへ
        let map = move |fx: f32, fy: f32| p(ox + fx as f64 * k, oy - fy as f64 * k);
        let mut b = Builder { map: &map, subs: Vec::new() };
        face.outline_glyph(gid, &mut b);
        subs.extend(b.subs.into_iter().filter(|(n, _)| n.len() >= 2));
        pen_x += face.glyph_hor_advance(gid).unwrap_or(0) as f64 * k;
    }
    if subs.is_empty() {
        return Err(if missing.is_empty() {
            "形になる文字がありません（空白だけ、または空です）".into()
        } else {
            format!("このフォントには「{}」の字形がありません", missing.iter().collect::<String>())
        });
    }
    let paths = subs
        .into_iter()
        .map(|(nodes, closed)| SubPath {
            extra: Default::default(),
            closed,
            nodes: nodes
                .into_iter()
                .map(|(q, i, o)| Node {
                    x: lit(q.x),
                    y: lit(q.y),
                    ix: i.map(|h| lit(h.x)),
                    iy: i.map(|h| lit(h.y)),
                    ox: o.map(|h| lit(h.x)),
                    oy: o.map(|h| lit(h.y)),
                    extra: Default::default(),
                })
                .collect(),
        })
        .collect();
    let mut entity = Entity::new_default("path", id);
    entity.paths = Some(paths);
    entity.style.fill = Some("currentColor".into());
    entity.style.stroke = Some("none".into());
    Ok(TextPath { entity, missing, line_height, has_kern, kerned })
}
