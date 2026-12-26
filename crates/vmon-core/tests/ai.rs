//! AI への修正依頼文。
use vmon_core::ai::fix_request;
use vmon_core::eval::evaluate;
use vmon_core::recipe::Recipe;

#[test]
fn clean_sample_needs_no_request_unless_asked() {
    let r = Recipe::from_json_str(vmon_core::samples::SAMPLES[0].1).unwrap();
    let ev = evaluate(&r);
    assert!(fix_request(&r, &ev, "").is_none());
    let s = fix_request(&r, &ev, "タブをもう少し広く").unwrap();
    assert!(s.contains("## 依頼\n\nタブをもう少し広く"));
    assert!(!s.contains("アプリが見つけた問題"));
    // 添えたレシピはそのまま読める
    let back = Recipe::from_ai_text(&s).unwrap();
    assert_eq!(back, r);
}

#[test]
fn problems_are_listed() {
    let r = Recipe::from_json_str(
        r#"{ "format": "vector-mon/recipe", "version": 1, "canvas": { "width": 24, "height": 24 },
             "style": { "stroke": "currentColor", "fill": "none", "stroke_width": 1 },
             "entities": [
               { "id": "a", "type": "line", "x1": 4, "y1": 12, "x2": 20, "y2": 12 },
               { "id": "b", "type": "line", "x1": 4, "y1": 4, "x2": "$nope", "y2": 8 }
             ],
             "constraints": [ { "type": "vertical", "a": "a", "note": "縦の棒" } ] }"#,
    )
    .unwrap();
    let s = fix_request(&r, &evaluate(&r), "").unwrap();
    assert!(s.contains("[エラー]"), "{s}");
    assert!(s.contains("[拘束] constraints[0] vertical a（意図: 縦の棒）"), "{s}");
    assert!(s.contains("[画素 24px] a:"), "{s}");
}
