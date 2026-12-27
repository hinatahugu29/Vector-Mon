//! 組み込みのサンプルレシピ（examples/recipes と同じもの）。

/// (表示名, JSON)
pub const SAMPLES: &[(&str, &str)] = &[
    ("フォルダ", include_str!("../../../examples/recipes/folder.json")),
    ("虫眼鏡", include_str!("../../../examples/recipes/magnifier.json")),
    ("歯車（回転配列）", include_str!("../../../examples/recipes/gear.json")),
    ("家（左右ミラー）", include_str!("../../../examples/recipes/house.json")),
    ("フォルダに追加（引き算）", include_str!("../../../examples/recipes/folder_add.json")),
    ("完了（2 色調）", include_str!("../../../examples/recipes/done_duotone.json")),
    ("お気に入り（角丸の星）", include_str!("../../../examples/recipes/star_rounded.json")),
    ("ゲージ（トリムした円弧）", include_str!("../../../examples/recipes/gauge.json")),
    ("リスト（線形配列）", include_str!("../../../examples/recipes/list.json")),
];
