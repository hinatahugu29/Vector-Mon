//! 限定方式の拘束ソルバー。
//!
//! 動かしてよいのは「拘束が参照している図形の、数値リテラルで書かれた寸法」だけ。
//! 式で決まる値やパラメータは動かさない（設計意図を壊さないため）。
//! 数値微分のヤコビアンと減衰付きガウス・ニュートン（Levenberg–Marquardt）で、元の値からなるべく動かさずに解く。
//! 解けなければ値は元に戻す。

#![allow(clippy::needless_range_loop)]

use std::collections::HashSet;

use crate::constraints::{TOLERANCE, residuals};
use crate::eval::Ctx;
use crate::recipe::{Num, Recipe, round4};

#[derive(Debug, Clone, PartialEq)]
pub struct SolveReport {
    pub solved: bool,
    /// (図形番号, 項目, 前の値, 新しい値)
    pub changed: Vec<(usize, String, f64, f64)>,
    pub before: f64,
    pub after: f64,
    pub message: String,
}

type Var = (usize, String);

/// 解いた値を、拘束を満たす範囲で粗い刻みに丸める。粗い順に試し、拘束が崩れない最初の刻みを取る。
/// 円周上の点のように無理数になる値は、どの刻みでも崩れるので 4 桁のまま残る。
fn nicen(recipe: &mut Recipe, pinned: &[Var], vars: &[Var], x0: &[f64]) {
    const STEPS: [f64; 6] = [1.0, 0.5, 0.25, 0.1, 0.05, 0.01];
    let mut fixed: Vec<Var> = pinned.to_vec();
    for k in 0..vars.len() {
        let cur = round4(get(recipe, &vars[k]));
        if (cur - x0[k]).abs() > 1e-9 {
            for step in STEPS {
                let cand = round4((cur / step).round() * step);
                if (cand - cur).abs() <= 1e-9 {
                    break;
                }
                // この値を切りのよい値に決め、ほかの（まだ決めていない）値で拘束を満たし直す
                let backup = recipe.clone();
                set(recipe, &vars[k], cand);
                let mut pins = fixed.clone();
                pins.push(vars[k].clone());
                if solve_inner(recipe, &pins, false).solved {
                    break;
                }
                *recipe = backup;
            }
        }
        fixed.push(vars[k].clone());
    }
}

fn collect_vars(recipe: &Recipe, pinned: &[Var]) -> Vec<Var> {
    let mut ents = Vec::new();
    let mut seen = HashSet::new();
    for c in recipe.constraints.iter().filter(|c| c.enabled) {
        for r in [&c.a, &c.b].into_iter().flatten() {
            let id = r.split('.').next().unwrap_or("");
            if let Some(i) = recipe.entity_index(id)
                && seen.insert(i)
            {
                ents.push(i);
            }
        }
    }
    let mut vars = Vec::new();
    for i in ents {
        let e = &recipe.entities[i];
        for key in e.field_keys() {
            if e.lock.iter().any(|l| l == &key) || pinned.iter().any(|(pi, pk)| *pi == i && *pk == key) {
                continue;
            }
            if let Some(Num::Lit(_)) = e.field(&key) {
                vars.push((i, key));
            }
        }
    }
    vars
}

fn get(recipe: &Recipe, v: &Var) -> f64 {
    match recipe.entities[v.0].field(&v.1) {
        Some(Num::Lit(x)) => *x,
        _ => 0.0,
    }
}

fn set(recipe: &mut Recipe, v: &Var, x: f64) {
    recipe.entities[v.0].set_field(&v.1, Num::Lit(x));
}

/// 判定できる拘束の残差を並べる。`shape` は各拘束の残差の個数（最初の評価で決める）。
fn residual_vector(recipe: &Recipe, shape: &[(usize, usize)]) -> Vec<f64> {
    let mut ctx = Ctx::new(recipe);
    let mut out = Vec::new();
    for &(ci, n) in shape {
        match residuals(&recipe.constraints[ci], &mut ctx) {
            Ok(r) if r.len() == n => out.extend(r),
            _ => out.extend(std::iter::repeat_n(1e3, n)),
        }
    }
    out
}

fn max_abs(r: &[f64]) -> f64 {
    r.iter().fold(0.0_f64, |a, v| a.max(v.abs()))
}

fn sq(r: &[f64]) -> f64 {
    r.iter().map(|v| v * v).sum()
}

/// (A) x = b をガウスの消去法で解く。
pub(crate) fn solve_linear(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for col in 0..n {
        let piv = (col..n).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[piv][col].abs() < 1e-14 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        for row in col + 1..n {
            let f = a[row][col] / a[col][col];
            if f == 0.0 {
                continue;
            }
            for k in col..n {
                a[row][k] -= f * a[col][k];
            }
            b[row] -= f * b[col];
        }
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        let s: f64 = (i + 1..n).map(|k| a[i][k] * x[k]).sum();
        x[i] = (b[i] - s) / a[i][i];
    }
    Some(x)
}

/// 拘束を満たすように数値の寸法を動かす。`pinned` は動かさない項目（ドラッグ中の点など）。
///
/// 端を揃える拘束（`a.left` と `b.left` など）は、先に図形の平行移動で直す（大きさを変えないため）。
/// それで全体が解けないときは、元の値から解き直す。
pub fn solve(recipe: &mut Recipe, pinned: &[Var]) -> SolveReport {
    let fixed: Vec<usize> = pinned.iter().map(|v| v.0).collect();
    let mut trial = recipe.clone();
    if crate::align::restore_edges(&mut trial, &fixed) {
        let before = worst_residual(recipe);
        let mut rep = solve_inner(&mut trial, pinned, true);
        if rep.solved {
            rep.before = before;
            rep.changed = changes(recipe, &trial);
            rep.message = format!("拘束を満たしました（{} 個の値を変更）", rep.changed.len());
            *recipe = trial;
            return rep;
        }
    }
    solve_inner(recipe, pinned, true)
}

/// 判定できる拘束の残差の最大。
fn worst_residual(recipe: &Recipe) -> f64 {
    let mut ctx = Ctx::new(recipe);
    recipe.constraints.iter().filter_map(|c| residuals(c, &mut ctx).ok()).map(|r| max_abs(&r)).fold(0.0, f64::max)
}

/// 2 つのレシピで違う数値の項目。
fn changes(old: &Recipe, new: &Recipe) -> Vec<(usize, String, f64, f64)> {
    let mut v = Vec::new();
    for (i, (a, b)) in old.entities.iter().zip(&new.entities).enumerate() {
        for k in b.field_keys() {
            if let (Some(Num::Lit(x)), Some(Num::Lit(y))) = (a.field(&k), b.field(&k))
                && (x - y).abs() > 1e-9
            {
                v.push((i, k, *x, *y));
            }
        }
    }
    v
}

fn solve_inner(recipe: &mut Recipe, pinned: &[Var], nice: bool) -> SolveReport {
    // 判定できる拘束と残差の個数
    let mut shape = Vec::new();
    {
        let mut ctx = Ctx::new(recipe);
        for (ci, c) in recipe.constraints.iter().enumerate() {
            if let Ok(r) = residuals(c, &mut ctx) {
                shape.push((ci, r.len()));
            }
        }
    }
    let mut report = SolveReport {
        solved: true,
        changed: Vec::new(),
        before: 0.0,
        after: 0.0,
        message: String::new(),
    };
    if shape.is_empty() {
        report.message = "判定できる拘束がありません".into();
        return report;
    }
    let mut r = residual_vector(recipe, &shape);
    report.before = max_abs(&r);
    report.after = report.before;
    if report.before <= TOLERANCE {
        report.message = "すべての拘束を満たしています".into();
        return report;
    }
    let vars = collect_vars(recipe, pinned);
    if vars.is_empty() {
        report.solved = false;
        report.message =
            "動かせる数値がありません（拘束の対象がすべて式・ロック・固定です）".into();
        return report;
    }
    let x0: Vec<f64> = vars.iter().map(|v| get(recipe, v)).collect();
    let mut x = x0.clone();
    let n = vars.len();
    let mut cost = sq(&r);
    let mut lambda = 1e-3;

    for _iter in 0..100 {
        if max_abs(&r) <= TOLERANCE * 0.05 {
            break;
        }
        // 数値微分のヤコビアン
        let m = r.len();
        let mut jac = vec![vec![0.0; n]; m];
        for j in 0..n {
            let h = 1e-6 * x[j].abs().max(1.0);
            set(recipe, &vars[j], x[j] + h);
            let rj = residual_vector(recipe, &shape);
            set(recipe, &vars[j], x[j]);
            for i in 0..m {
                jac[i][j] = (rj[i] - r[i]) / h;
            }
        }
        let mut a = vec![vec![0.0; n]; n];
        let mut g = vec![0.0; n];
        for i in 0..m {
            for j in 0..n {
                g[j] += jac[i][j] * r[i];
                for k in j..n {
                    a[j][k] += jac[i][j] * jac[i][k];
                }
            }
        }
        for j in 0..n {
            for k in 0..j {
                a[j][k] = a[k][j];
            }
        }
        let mut accepted = false;
        for _ in 0..12 {
            let mut al = a.clone();
            for (j, row) in al.iter_mut().enumerate() {
                row[j] += lambda;
            }
            let Some(delta) = solve_linear(al, g.iter().map(|v| -v).collect()) else {
                lambda *= 10.0;
                continue;
            };
            let xn: Vec<f64> = x.iter().zip(&delta).map(|(a, d)| a + d).collect();
            for (v, val) in vars.iter().zip(&xn) {
                set(recipe, v, *val);
            }
            let rn = residual_vector(recipe, &shape);
            let cn = sq(&rn);
            if cn < cost {
                x = xn;
                r = rn;
                cost = cn;
                lambda = (lambda / 3.0).max(1e-12);
                accepted = true;
                break;
            }
            for (v, val) in vars.iter().zip(&x) {
                set(recipe, v, *val);
            }
            lambda *= 4.0;
        }
        if !accepted {
            break;
        }
    }

    // 丸めて書き戻し、もう一度確かめる
    for (v, val) in vars.iter().zip(&x) {
        set(recipe, v, round4(*val));
    }
    let rf = residual_vector(recipe, &shape);
    report.after = max_abs(&rf);
    if report.after <= TOLERANCE {
        // 拘束を満たしたまま、変わった値をなるべく切りのよい刻みにそろえる（3.7293 より 3.75 や 4 がうれしい）
        if nice {
            nicen(recipe, pinned, &vars, &x0);
            for (k, v) in vars.iter().enumerate() {
                x[k] = get(recipe, v);
            }
            report.after = max_abs(&residual_vector(recipe, &shape));
        }
        for (k, v) in vars.iter().enumerate() {
            let new = round4(x[k]);
            if (new - x0[k]).abs() > 1e-9 {
                report.changed.push((v.0, v.1.clone(), x0[k], new));
            }
        }
        report.message = format!("拘束を満たしました（{} 個の値を変更）", report.changed.len());
    } else {
        for (v, val) in vars.iter().zip(&x0) {
            set(recipe, v, *val);
        }
        report.solved = false;
        report.message = format!(
            "拘束を満たせませんでした（残差 {:.4}）。ソルバーは値を変えていません。拘束が矛盾しているか、動かせる数値が足りません",
            report.after
        );
        report.after = report.before;
    }
    report
}
