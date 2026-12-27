//! パラメータの範囲の両端の点検: 各パラメータを 1 つずつ min・max にしてレシピを作り直し、
//! 既定値では出ていなかった問題（エラー・消える図形・満たさなくなる拘束・見た目の点検）を探す。
//!
//! ほかのパラメータは既定値のまま。2 つ以上を同時に端へ寄せた組み合わせは調べない。
//! 値が式のパラメータ、min / max のないパラメータ、端が既定値と同じものは調べない。

use crate::constraints::ConstraintState;
use crate::eval::{Evaluation, Level, evaluate};
use crate::geom::P;
use crate::looks::{LookKind, check_looks};
use crate::recipe::{Num, Recipe, fmt_num};

/// どちらの端か。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Min,
    Max,
}

impl End {
    pub fn label(self) -> &'static str {
        match self {
            End::Min => "min",
            End::Max => "max",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RangeIssue {
    pub param: String,
    pub end: End,
    pub value: f64,
    /// 関わる図形（なければ None）。
    pub entity: Option<usize>,
    pub message: String,
}

impl RangeIssue {
    /// 「padding = 4（max）で: …」の形。
    pub fn text(&self) -> String {
        format!("{} = {}（{}）で: {}", self.param, fmt_num(self.value), self.end.label(), self.message)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RangeReport {
    pub issues: Vec<RangeIssue>,
    /// 調べた端の数。
    pub checked: usize,
}

/// 描画単位ごとの大きさ（変換後の外接矩形の長い方の辺）を図形ごとに最大で集める。
fn sizes(recipe: &Recipe, ev: &Evaluation) -> Vec<f64> {
    let mut v = vec![0.0f64; recipe.entities.len()];
    for it in &ev.scene {
        if it.construction || it.cutter || it.entity >= v.len() {
            continue;
        }
        let mut min = P { x: f64::INFINITY, y: f64::INFINITY };
        let mut max = P { x: f64::NEG_INFINITY, y: f64::NEG_INFINITY };
        for (pts, _) in it.geom.flatten(0.02) {
            for q in pts {
                let q = it.transform.apply(q);
                min = P { x: min.x.min(q.x), y: min.y.min(q.y) };
                max = P { x: max.x.max(q.x), y: max.y.max(q.y) };
            }
        }
        if min.x.is_finite() {
            v[it.entity] = v[it.entity].max((max.x - min.x).max(max.y - min.y));
        }
    }
    v
}

struct Snapshot {
    errors: Vec<(String, String)>,
    sizes: Vec<f64>,
    satisfied: Vec<usize>,
    looks: Vec<(LookKind, usize, Option<usize>, String)>,
}

fn snapshot(recipe: &Recipe, ev: &Evaluation) -> Snapshot {
    Snapshot {
        errors: ev.diagnostics.iter().filter(|d| d.level == Level::Error).map(|d| (d.place.clone(), d.message.clone())).collect(),
        sizes: sizes(recipe, ev),
        satisfied: ev
            .constraints
            .iter()
            .filter(|s| matches!(s.state, ConstraintState::Satisfied) && recipe.constraints.get(s.index).is_some_and(|c| c.enabled))
            .map(|s| s.index)
            .collect(),
        looks: check_looks(recipe, ev).issues.into_iter().map(|i| (i.kind, i.entity, i.other, i.message)).collect(),
    }
}

/// 範囲の両端の点検。
pub fn check_ranges(recipe: &Recipe) -> RangeReport {
    let base_ev = evaluate(recipe);
    let long = base_ev.width.max(base_ev.height);
    let tiny = if long > 0.0 { 0.05 * long / 24.0 } else { 0.0 };
    let base = snapshot(recipe, &base_ev);
    let mut rep = RangeReport::default();
    for (pi, p) in recipe.parameters.0.iter().enumerate() {
        let Num::Lit(v0) = p.value else { continue };
        for (end, bound) in [(End::Min, p.min), (End::Max, p.max)] {
            let Some(b) = bound else { continue };
            if (b - v0).abs() < 1e-9 {
                continue;
            }
            rep.checked += 1;
            let mut r = recipe.clone();
            r.parameters.0[pi].value = Num::Lit(b);
            let ev = evaluate(&r);
            let snap = snapshot(&r, &ev);
            let mut push = |entity: Option<usize>, message: String| {
                rep.issues.push(RangeIssue { param: p.name.clone(), end, value: b, entity, message });
            };
            for (place, msg) in &snap.errors {
                if !base.errors.iter().any(|(pl, m)| pl == place && m == msg) {
                    push(None, format!("エラー {place}: {msg}"));
                }
            }
            for (i, (s0, s1)) in base.sizes.iter().zip(&snap.sizes).enumerate() {
                if *s0 > tiny && *s1 <= tiny {
                    let id = &recipe.entities[i].id;
                    push(Some(i), format!("{id} が大きさ 0 になって消えます"));
                }
            }
            for ci in &base.satisfied {
                let still = ev.constraints.iter().any(|s| s.index == *ci && matches!(s.state, ConstraintState::Satisfied));
                if !still {
                    let c = &recipe.constraints[*ci];
                    let note = c.note.as_deref().map(|n| format!("（{n}）")).unwrap_or_default();
                    push(None, format!("拘束 [{ci}] {}{note} を満たさなくなります", c.kind));
                }
            }
            for (kind, e, o, msg) in &snap.looks {
                // 既定値でも同じ図形・同じ種類で出ているものは除く（数値だけ違う同じ問題）
                if base.looks.iter().any(|(k, be, bo, _)| k == kind && be == e && bo == o) {
                    continue;
                }
                // 消えた図形の見た目は、消えたことだけ言えば足りる
                if snap.sizes.get(*e).is_some_and(|s| *s <= tiny) {
                    continue;
                }
                push(Some(*e), format!("[見た目・{}] {msg}", kind.label()));
            }
        }
    }
    rep
}
