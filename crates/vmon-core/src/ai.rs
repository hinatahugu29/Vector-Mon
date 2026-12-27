//! チャット AI への修正依頼文。エラー・満たしていない拘束・にじむ辺を並べ、今のレシピを添える。

use crate::constraints::ConstraintState;
use crate::eval::{Evaluation, Level};
use crate::recipe::Recipe;

/// 修正依頼文。`request` は人が書き足す依頼（空なら問題の修正だけを頼む）。
/// 問題が 1 つもなく `request` も空なら None。
pub fn fix_request(recipe: &Recipe, ev: &Evaluation, request: &str) -> Option<String> {
    let mut problems: Vec<String> = Vec::new();
    for d in &ev.diagnostics {
        let tag = if d.level == Level::Error { "エラー" } else { "警告" };
        problems.push(format!("- [{tag}] {}: {}", d.place, d.message));
    }
    for st in &ev.constraints {
        let c = &recipe.constraints[st.index];
        if !c.enabled {
            continue;
        }
        let what = format!(
            "constraints[{}] {} {}{}",
            st.index,
            c.kind,
            c.a.as_deref().unwrap_or(""),
            c.b.as_deref().map(|b| format!(" {b}")).unwrap_or_default()
        );
        let note = c.note.as_deref().map(|n| format!("（意図: {n}）")).unwrap_or_default();
        match &st.state {
            ConstraintState::Satisfied => {}
            ConstraintState::Violated => {
                problems.push(format!("- [拘束] {what}{note} を満たしていません（残差 {:.3}）", st.residual))
            }
            ConstraintState::Unevaluated(r) => problems.push(format!("- [拘束] {what}{note} を評価できません: {r}")),
        }
    }
    let px = ev.width.max(ev.height).round().max(1.0) as u32;
    let rep = crate::pixel::check_pixels(recipe, ev, px);
    for n in &rep.notes {
        problems.push(format!("- [画素 {px}px] {n}"));
    }
    for i in &rep.issues {
        problems.push(format!("- [画素 {px}px] {}: {}", i.id, i.message));
    }
    for i in crate::looks::check_looks(recipe, ev).issues {
        problems.push(format!("- [見た目・{}] {}", i.kind.label(), i.message));
    }
    for i in crate::ranges::check_ranges(recipe).issues {
        problems.push(format!("- [範囲の端] {}", i.text()));
    }
    for n in crate::color::color_notes(recipe, ev) {
        problems.push(format!("- [色] {n}"));
    }
    let request = request.trim();
    if problems.is_empty() && request.is_empty() {
        return None;
    }
    let mut s = String::from("Vector-Mon のアイコンのレシピを直してください。\n\n");
    if !request.is_empty() {
        s += &format!("## 依頼\n\n{request}\n\n");
    }
    if !problems.is_empty() {
        s += "## アプリが見つけた問題\n\n";
        s += &problems.join("\n");
        s += "\n\n";
    }
    s += "## お願い\n\n\
- 直したレシピ JSON の全体を 1 つの ```json コードブロックで返してください（format / version はそのまま）。\n\
- 寸法はパラメータと式（$名前、@id.項目）で表し、関係が崩れないようにしてください。数値の直書きで辻褄を合わせないでください。\n\
- 拘束は「確かめる宣言」です。拘束を消して問題を隠さず、図形の式の側を直してください。意図が合わない拘束だけは理由を添えて変えてください。\n\
- 画素の問題は、24 px などで水平・垂直の辺が整数画素に乗るように位置や線幅を選ぶ、という意味です。\n\
- 見た目の問題は、線幅の分の太さ（線は輪郭から線幅/2 ずつ広がり、round の線端は端点から線幅/2 はみ出す）まで含めて形が崩れて見える、という意味です。寸法の式やパラメータを直して解消してください。\n\
- 範囲の端の問題は、そのパラメータを min / max にしたときだけ崩れる、という意味です。式で崩れないようにするか、崩れない範囲に min / max を狭めてください（狭めたときは理由を書いてください）。\n\
- 何を変えたかを JSON の前に短く書いてください。\n\n";
    s += "## 今のレシピ\n\n```json\n";
    s += recipe.to_json_pretty().trim_end();
    s += "\n```\n";
    Some(s)
}
