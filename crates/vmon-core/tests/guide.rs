//! AI 向けの説明書（docs/recipe-guide.md）の例が、そのまま読めてエラーなく描けることを確かめる。
use vmon_core::eval::{Level, evaluate};
use vmon_core::recipe::Recipe;

const GUIDE: &str = include_str!("../../../docs/recipe-guide.md");

fn json_blocks() -> Vec<String> {
    let text = GUIDE.replace("\r\n", "\n");
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for line in text.lines() {
        match (&mut cur, line.trim_start()) {
            (None, l) if l.starts_with("```json") => cur = Some(String::new()),
            (Some(_), l) if l.starts_with("```") => out.push(cur.take().unwrap()),
            (Some(s), _) => {
                s.push_str(line);
                s.push('\n');
            }
            _ => {}
        }
    }
    out
}

fn errors(r: &Recipe) -> Vec<String> {
    evaluate(r).diagnostics.iter().filter(|d| d.level == Level::Error).map(|d| d.message.clone()).collect()
}

#[test]
fn shape_examples_draw_without_errors() {
    let block = json_blocks().into_iter().find(|b| b.contains("\"id\": \"half\"")).expect("図形の例");
    // 1 行 1 図形（複数行にまたがる図形もある）を、図形の一覧にする
    let list = format!("[{}]", block.trim().replace("}\n{", "},\n{"));
    let json = format!(
        r#"{{ "version": 1, "canvas": {{ "width": 24, "height": 24 }}, "parameters": {{ "level": 0.6 }}, "entities": {list} }}"#
    );
    let r: Recipe = serde_json::from_str(&json).expect("図形の例が読める");
    assert!(r.entities.iter().any(|e| e.kind == "path"), "パスの例がある");
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
}

#[test]
fn full_sample_draws_without_errors() {
    let block = json_blocks().into_iter().find(|b| b.contains("\"name\": \"虫眼鏡\"")).expect("虫眼鏡の例");
    let r = Recipe::from_ai_text(&block).expect("虫眼鏡の例が読める");
    assert!(errors(&r).is_empty(), "{:?}", errors(&r));
}

#[test]
fn references_keep_their_shape_id() {
    // `.right` や ".p1.x" のように、図形の id が抜けた参照を書いていないか
    let bad: Vec<&str> = GUIDE
        .lines()
        .filter(|l| {
            let b = l.as_bytes();
            b.windows(3).any(|w| (w[0] == b'`' || w[0] == b'"') && w[1] == b'.' && w[2].is_ascii_alphabetic())
        })
        .collect();
    assert!(bad.is_empty(), "id の抜けた参照: {bad:#?}");
}
