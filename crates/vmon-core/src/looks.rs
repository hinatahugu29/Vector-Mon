//! 見た目の点検: 線幅の分の太さまで含めると崩れて見える形を探す。
//!
//! 座標は正しくても、線は輪郭の中心から線幅/2 ずつ広がり、round の線端は端点から線幅/2 はみ出す。
//! そのせいで起きる、よくある失敗を調べる（AI 向けの説明書の「よくある失敗と避け方」と同じ考え方）。
//!
//! - 団子: 線だけの円・楕円・矩形の内側の穴が、線幅でつぶれる。
//! - はみ出し: 描かれる範囲（線の太さ・線端・切り抜き込み）がキャンバスの外へ出る。
//! - くっつき・すき間: 交わらない 2 つの図形の線が、線幅を含めると重なる、またはすき間が 1 px 未満。
//! - 浮き: 開いた線の端が、ほかの図形から少しだけ（1 px 未満のすき間で）離れている。
//! - 越えた端: 開いた線の端が、交わる相手の中心線を少しだけ越えて、丸い端がはみ出す。
//!
//! 「1 px」はキャンバスの長辺を 24 としたときの 1（長辺 / 24）。補助線と切り抜きの型は調べない。
//! 塗りの図形の内側にある図形（バッジの上の記号など）は、重ねる意図とみなして組にしない。

use crate::eval::{Evaluation, Paint, SceneItem};
use crate::geom::{Geom, P};
use crate::recipe::{Recipe, fmt_num};

/// 見つかった問題の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookKind {
    Blob,
    Overflow,
    TooClose,
    Floating,
    Overshoot,
}

impl LookKind {
    pub fn label(self) -> &'static str {
        match self {
            LookKind::Blob => "団子",
            LookKind::Overflow => "はみ出し",
            LookKind::TooClose => "くっつき",
            LookKind::Floating => "浮き",
            LookKind::Overshoot => "越えた端",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LookIssue {
    pub kind: LookKind,
    pub entity: usize,
    /// 組の問題なら相手の図形。
    pub other: Option<usize>,
    pub message: String,
    /// 並べるときの重さ（大きいほど目立つ）。
    severity: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LookReport {
    pub issues: Vec<LookIssue>,
    /// 描画要素が多すぎて、図形どうしの組を調べなかった。
    pub pairs_skipped: bool,
}

/// 組の点検をする描画要素の数の上限（組の数は 2 乗で増える）。
const MAX_PAIR_ITEMS: usize = 400;
/// 組の点検を省いたときの知らせ。
pub const PAIRS_SKIPPED: &str = "描画要素が多いので、図形どうしのくっつき・浮き・越えた端は調べていません";

const TOL: f64 = 0.02;

fn f(v: f64) -> String {
    fmt_num((v * 100.0).round() / 100.0)
}

/// 調べる描画単位 1 つ分（変換後の座標）。
struct Item<'a> {
    it: &'a SceneItem,
    /// 線幅（変換の拡大縮小込み、線がなければ 0）。
    w: f64,
    filled: bool,
    lines: Vec<(Vec<P>, bool)>,
    min: P,
    max: P,
}

fn prepare(it: &SceneItem) -> Option<Item<'_>> {
    if it.construction || it.cutter {
        return None;
    }
    let stroked = it.style.stroke != Paint::None && it.style.width > 0.0;
    let filled = it.style.fill != Paint::None && it.geom.is_closed();
    if !stroked && !filled {
        return None;
    }
    let t = &it.transform;
    let o = t.apply(P { x: 0.0, y: 0.0 });
    let k = t.apply(P { x: 1.0, y: 0.0 }).dist(o);
    let lines: Vec<(Vec<P>, bool)> = it
        .geom
        .flatten(TOL)
        .into_iter()
        .map(|(pts, closed)| (pts.into_iter().map(|q| t.apply(q)).collect::<Vec<P>>(), closed))
        .filter(|(pts, _)| !pts.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let mut min = P { x: f64::INFINITY, y: f64::INFINITY };
    let mut max = P { x: f64::NEG_INFINITY, y: f64::NEG_INFINITY };
    for q in lines.iter().flat_map(|(p, _)| p) {
        min = P { x: min.x.min(q.x), y: min.y.min(q.y) };
        max = P { x: max.x.max(q.x), y: max.y.max(q.y) };
    }
    Some(Item { it, w: if stroked { it.style.width * k } else { 0.0 }, filled, lines, min, max })
}

/// 線分の組（閉じた線は最後に始点へ戻る）。
fn segs(lines: &[(Vec<P>, bool)]) -> Vec<(P, P)> {
    let mut v = Vec::new();
    for (pts, closed) in lines {
        if pts.len() == 1 {
            v.push((pts[0], pts[0]));
        }
        v.extend(pts.windows(2).map(|w| (w[0], w[1])));
        if *closed && pts.len() > 2 {
            v.push((pts[pts.len() - 1], pts[0]));
        }
    }
    v
}

/// 折れ線の集まり（点の並びと、閉じているか）。
type Lines = Vec<(Vec<P>, bool)>;

/// 描かれる範囲（線の太さ・切り抜き込み）の輪郭。
fn visible(it: &SceneItem, ev: &Evaluation) -> Lines {
    let (shapes, _) = crate::outline::area_of(std::iter::once(it), &ev.cuts, TOL);
    shapes.into_iter().flatten().filter(|c| !c.is_empty()).map(|c| (c.into_iter().map(|q| P { x: q[0], y: q[1] }).collect(), true)).collect()
}

/// 描かれる範囲どうしのすき間（重なっていれば 0、`limit` より離れているか、どちらかが見えなければ無限大）。
fn visible_gap(a: &[(Vec<P>, bool)], b: &[(Vec<P>, bool)], limit: f64) -> f64 {
    let (Some(p), Some(q)) = (a.first(), b.first()) else { return f64::INFINITY };
    if inside(p.0[0], b) || inside(q.0[0], a) {
        return 0.0;
    }
    nearest_at(&segs(a), &segs(b), limit).0
}

fn point_seg(q: P, a: P, b: P) -> f64 {
    let ab = b.sub(a);
    let l2 = ab.dot(ab);
    if l2 < 1e-18 {
        return q.dist(a);
    }
    let t = (q.sub(a).dot(ab) / l2).clamp(0.0, 1.0);
    q.dist(a.add(ab.scale(t)))
}

fn cross(a: P, b: P) -> f64 {
    a.x * b.y - a.y * b.x
}

fn seg_cross(a: P, b: P, c: P, d: P) -> bool {
    let (r, s) = (b.sub(a), d.sub(c));
    let den = cross(r, s);
    if den.abs() < 1e-15 {
        return false;
    }
    let t = cross(c.sub(a), s) / den;
    let u = cross(c.sub(a), r) / den;
    (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)
}

fn closest(q: P, a: P, b: P) -> P {
    let ab = b.sub(a);
    let l2 = ab.dot(ab);
    if l2 < 1e-18 {
        return a;
    }
    a.add(ab.scale((q.sub(a).dot(ab) / l2).clamp(0.0, 1.0)))
}

/// 2 つの線の集まりのいちばん近い距離と、そのときの 2 点の中点。
fn nearest_at(a: &[(P, P)], b: &[(P, P)], limit: f64) -> (f64, P) {
    let mut best = (f64::INFINITY, P { x: 0.0, y: 0.0 });
    for &(p, q) in a {
        let (lo, hi) = (P { x: p.x.min(q.x) - limit, y: p.y.min(q.y) - limit }, P { x: p.x.max(q.x) + limit, y: p.y.max(q.y) + limit });
        for &(r, s) in b {
            if r.x.max(s.x) < lo.x || r.x.min(s.x) > hi.x || r.y.max(s.y) < lo.y || r.y.min(s.y) > hi.y {
                continue;
            }
            if seg_cross(p, q, r, s) {
                return (0.0, p);
            }
            for (x, y) in [(p, closest(p, r, s)), (q, closest(q, r, s)), (closest(r, p, q), r), (closest(s, p, q), s)] {
                let d = x.dist(y);
                if d < best.0 {
                    best = (d, x.add(y).scale(0.5));
                }
            }
        }
    }
    best
}

/// 開いた線の端 `run[0]` が、相手の線の方を向いているか（端の先へ伸ばした向きと、いちばん近い点への向きが 45° 以内）。
fn points_at(run: &[P], b: &[(P, P)]) -> bool {
    let (q, prev) = (run[0], run[1]);
    let out = q.sub(prev);
    let mut best = (f64::INFINITY, q);
    for &(r, s) in b {
        let ab = s.sub(r);
        let l2 = ab.dot(ab);
        let t = if l2 < 1e-18 { 0.0 } else { (q.sub(r).dot(ab) / l2).clamp(0.0, 1.0) };
        let c = r.add(ab.scale(t));
        let d = q.dist(c);
        if d < best.0 {
            best = (d, c);
        }
    }
    let to = best.1.sub(q);
    let (lo, lt) = (out.len(), to.len());
    lo > 1e-12 && lt > 1e-12 && out.dot(to) / (lo * lt) > std::f64::consts::FRAC_1_SQRT_2
}

fn dist_to(q: P, b: &[(P, P)]) -> f64 {
    b.iter().map(|&(r, s)| point_seg(q, r, s)).fold(f64::INFINITY, f64::min)
}

/// 点が塗りの範囲（閉じた線の内側、偶奇規則）にあるか。
fn inside(q: P, lines: &[(Vec<P>, bool)]) -> bool {
    let mut odd = false;
    for (pts, closed) in lines {
        if !closed || pts.len() < 3 {
            continue;
        }
        let n = pts.len();
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            if (a.y > q.y) != (b.y > q.y) && q.x < a.x + (q.y - a.y) / (b.y - a.y) * (b.x - a.x) {
                odd = !odd;
            }
        }
    }
    odd
}

/// 開いた線の端（端の点と、端から内へ向かう線の点の並び）。
fn open_ends(lines: &[(Vec<P>, bool)]) -> Vec<Vec<P>> {
    let mut v = Vec::new();
    for (pts, closed) in lines {
        if *closed || pts.len() < 2 {
            continue;
        }
        v.push(pts.clone());
        v.push(pts.iter().rev().copied().collect());
    }
    v
}

/// 端から線に沿って `limit` までの間で、相手の線と交わる位置（端からの長さ）。
fn crossing_from_end(run: &[P], b: &[(P, P)], limit: f64) -> Option<f64> {
    let mut s = 0.0;
    for w in run.windows(2) {
        let (p, q) = (w[0], w[1]);
        let l = p.dist(q);
        // この区間で最初に交わる点
        let mut hit: Option<f64> = None;
        for &(r, t) in b {
            let (rr, ss) = (q.sub(p), t.sub(r));
            let den = cross(rr, ss);
            if den.abs() < 1e-15 {
                continue;
            }
            let u = cross(r.sub(p), ss) / den;
            let v = cross(r.sub(p), rr) / den;
            if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
                hit = Some(hit.map_or(u, |h: f64| h.min(u)));
            }
        }
        if let Some(u) = hit {
            return Some(s + u * l);
        }
        s += l;
        if s > limit {
            return None;
        }
    }
    None
}

fn label(recipe: &Recipe, it: &SceneItem) -> String {
    let id = recipe.entities.get(it.entity).map_or("?", |e| e.id.as_str());
    if it.copy { format!("{id}（複製）") } else { id.to_string() }
}

/// 見た目の点検。
pub fn check_looks(recipe: &Recipe, ev: &Evaluation) -> LookReport {
    let long = ev.width.max(ev.height);
    if long <= 0.0 {
        return LookReport::default();
    }
    let unit = long / 24.0;
    let eps = 0.05 * unit;
    let min_gap = unit;
    let items: Vec<Item> = ev.scene.iter().filter_map(prepare).collect();
    let mut issues: Vec<LookIssue> = Vec::new();
    let push = |issues: &mut Vec<LookIssue>, i: LookIssue| {
        // 同じ図形（組なら同じ組）・同じ種類は、いちばん目立つものだけ
        let key = |x: &LookIssue| {
            let (a, b) = (x.entity, x.other.unwrap_or(usize::MAX));
            (x.kind, a.min(b), a.max(b))
        };
        match issues.iter_mut().find(|x| key(x) == key(&i)) {
            Some(x) if x.severity < i.severity => *x = i,
            Some(_) => {}
            None => issues.push(i),
        }
    };

    // 団子: 線だけの円・楕円・矩形の内側の穴
    for item in items.iter().filter(|x| !x.it.copy && x.w > 0.0 && !x.filled) {
        let k = if item.w > 0.0 { item.w / item.it.style.width } else { 1.0 };
        let (inner, what) = match &item.it.geom {
            Geom::Circle { r, .. } => (r * k - item.w / 2.0, "円"),
            Geom::Ellipse { rx, ry, .. } => (rx.min(*ry) * k - item.w / 2.0, "楕円"),
            Geom::Rect { w, h, .. } => (w.min(*h) * k / 2.0 - item.w / 2.0, "矩形"),
            _ => continue,
        };
        if inner < 0.5 * unit {
            let id = label(recipe, item.it);
            let message = if inner <= 0.0 {
                format!("{id}: 線だけの{what}が線幅 {} に対して小さく、内側が埋まって塗りの形に見えます（小さい丸は塗りだけの円に、穴を見せるなら大きく）", f(item.w))
            } else {
                format!("{id}: 線だけの{what}の内側の穴が {} しかなく、つぶれて見えます（大きくするか、塗りだけの形に）", f(2.0 * inner))
            };
            push(&mut issues, LookIssue { kind: LookKind::Blob, entity: item.it.entity, other: None, message, severity: 1.0 - inner });
        }
    }

    // はみ出し: 描かれる範囲（線の太さ・線端・切り抜き込み）
    for item in &items {
        let (shapes, _) = crate::outline::area_of(std::iter::once(item.it), &ev.cuts, TOL);
        let pts = shapes.iter().flatten().flatten();
        let mut over: f64 = 0.0;
        for q in pts {
            over = over.max(-q[0]).max(-q[1]).max(q[0] - ev.width).max(q[1] - ev.height);
        }
        if over > eps {
            let id = label(recipe, item.it);
            let message = format!(
                "{id}: 描かれる線がキャンバスの外へ {} 出ています（線は輪郭から線幅/2、round の線端は端点から線幅/2 外へ出ます。輪郭や端点を端から線幅/2 以上内側に）",
                f(over)
            );
            push(&mut issues, LookIssue { kind: LookKind::Overflow, entity: item.it.entity, other: None, message, severity: over });
        }
    }

    // 組の点検
    let pairs_skipped = items.len() > MAX_PAIR_ITEMS;
    let items = if pairs_skipped { Vec::new() } else { items };
    // 切り抜きのある図形とその相手だけ、実際に描かれる範囲を作って使い回す
    let mut areas: Vec<Option<Lines>> = items.iter().map(|_| None).collect();
    let all_segs: Vec<Vec<(P, P)>> = items.iter().map(|x| segs(&x.lines)).collect();
    for i in 0..items.len() {
        for j in (i + 1)..items.len() {
            let (a, b) = (&items[i], &items[j]);
            if a.it.entity == b.it.entity && !(a.it.copy || b.it.copy) {
                continue;
            }
            let reach = (a.w + b.w) / 2.0 + min_gap;
            if a.max.x + reach < b.min.x || b.max.x + reach < a.min.x || a.max.y + reach < b.min.y || b.max.y + reach < a.min.y {
                continue;
            }
            // 塗りの図形の内側に置いた図形は、重ねる意図とみなす
            let first = |x: &Item| x.lines[0].0[0];
            if (a.filled && inside(first(b), &a.lines)) || (b.filled && inside(first(a), &b.lines))
            {
                continue;
            }
            let (sa, sb) = (&all_segs[i], &all_segs[j]);
            let (d, mid) = nearest_at(sa, sb, reach);
            let (la, lb) = (label(recipe, a.it), label(recipe, b.it));
            // 切り抜きで空けたすき間があるなら、描かれる範囲で見て十分に離れていれば問題ない（バッジの周りなど）
            let mut cut_gap = None;
            if d < reach && !(a.it.cuts.is_empty() && b.it.cuts.is_empty()) {
                for k in [i, j] {
                    if areas[k].is_none() {
                        areas[k] = Some(visible(items[k].it, ev));
                    }
                }
                let g = visible_gap(areas[i].as_ref().unwrap(), areas[j].as_ref().unwrap(), min_gap);
                if g >= min_gap - eps {
                    continue;
                }
                cut_gap = Some(g).filter(|g| *g > eps);
            }
            if d <= eps {
                // 交わっている: 開いた線の端が、相手の中心線を少しだけ越えていないか
                for (x, y, sy, lx, ly) in [(a, b, sb, &la, &lb), (b, a, sa, &lb, &la)] {
                    if x.w <= 0.0 {
                        continue;
                    }
                    // 線幅の半分ずつ、または 1.5 px より長く越えるのは、わざと出している（ふたの張り出しなど）とみなす。
                    // 0.25 px より短い越え方は見えない（角丸の角に端を置いたときなど）。
                    let limit = (0.9 * (x.w + y.w) / 2.0).min(1.5 * unit);
                    for run in open_ends(&x.lines) {
                        if let Some(s) = crossing_from_end(&run, sy, limit)
                            && s > 0.25 * unit
                            && s < limit
                            && dist_to(run[0], sy) > eps
                        {
                            let message = format!(
                                "{lx} の端が {ly} の中心線を {} 越えていて、丸い端が外へはみ出して見えます（端は相手の中心線で止める）",
                                f(s)
                            );
                            push(&mut issues, LookIssue { kind: LookKind::Overshoot, entity: x.it.entity, other: Some(y.it.entity), message, severity: s });
                        }
                    }
                }
                continue;
            }
            // 曲線を折れ線にした分（内側へ最大 TOL ずつ）だけ、すき間は広めに出るので、境目は少し甘くする
            let gap = d - (a.w + b.w) / 2.0;
            if gap >= min_gap - eps {
                continue;
            }
            let gap = cut_gap.unwrap_or(if gap.abs() < eps { 0.0 } else { gap });
            // すき間がほかの図形の線や塗りに隠れているなら見えない（歯車の歯の付け根が外周の線の下にある など）
            let hidden = items.iter().enumerate().any(|(k, c)| {
                let h = c.w / 2.0;
                let near = mid.x >= c.min.x - h && mid.x <= c.max.x + h && mid.y >= c.min.y - h && mid.y <= c.max.y + h;
                k != i && k != j && near && ((c.w > 0.0 && dist_to(mid, &all_segs[k]) <= c.w / 2.0) || (c.filled && inside(mid, &c.lines)))
            });
            if hidden {
                continue;
            }
            let need = (a.w + b.w) / 2.0 + min_gap;
            // いちばん近いのが開いた線の端なら「浮き」
            let end_near = |x: &Item, sy: &[(P, P)]| open_ends(&x.lines).iter().any(|run| (dist_to(run[0], sy) - d).abs() < eps && points_at(run, sy));
            if gap > 0.0 && (end_near(a, sb) || end_near(b, sa)) {
                let (e, o, le, lo) = if end_near(a, sb) { (a, b, &la, &lb) } else { (b, a, &lb, &la) };
                let message = format!(
                    "{le} の端が {lo} から少しだけ離れていて（すき間 {}）、浮いて見えます（つなぐなら端を相手の線に合わせ、離すなら中心線同士を {} 以上）",
                    f(gap),
                    f(need)
                );
                push(&mut issues, LookIssue { kind: LookKind::Floating, entity: e.it.entity, other: Some(o.it.entity), message, severity: min_gap - gap });
            } else if gap <= 0.0 && (end_near(a, sb) || end_near(b, sa)) {
                // 端が相手の線の太さの中にある: つながって見えるので問題にしない
            } else {
                let message = if gap <= 0.0 {
                    format!("{la} と {lb} の線が、交わっていないのに線幅を含めると{}、くっついて見えます（中心線の間 {}。中心線同士を {} 以上離すか、交わらせる）", if gap == 0.0 { "触れて" } else { "重なって" }, f(d), f(need))
                } else {
                    format!("{la} と {lb} のすき間が {} しかなく、つぶれて見えます（中心線同士を {} 以上離す）", f(gap), f(need))
                };
                push(&mut issues, LookIssue { kind: LookKind::TooClose, entity: a.it.entity, other: Some(b.it.entity), message, severity: min_gap - gap });
            }
        }
    }
    issues.sort_by(|x, y| y.severity.partial_cmp(&x.severity).unwrap_or(std::cmp::Ordering::Equal));
    LookReport { issues, pairs_skipped }
}
