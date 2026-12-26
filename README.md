# Vector-Mon（仮称・試作）

アイコンを「図形の集まり」ではなく「寸法と関係のレシピ」として作る、小さなデスクトップアプリの試作です。
Grid-Mon（グリッドとレシピ JSON でロゴを作る）の兄弟アプリで、こちらは連続的なベクター図形・パラメータ・拘束を扱います。

- レシピ JSON が正本。画面の図形はレシピから毎回生成されます
- 寸法には数値のほか `$padding`、`12 - $padding`、`@lens.cx` のような安全な式を書けます
- 拘束（水平・垂直・一致・対称・等しい・接線・距離・角度・同心など）は毎回判定し、✔ / ✖ / ？（未評価）で表示します
- 汎用ベクターエディタは目指しません。設計は [docs/design.md](docs/design.md)

## 構成

| クレート | 内容 |
|---|---|
| `crates/vmon-core` | レシピ・式・評価・拘束判定と限定ソルバー・SVG / PNG 書き出し（GUI 非依存） |
| `crates/vmon-app` | egui デスクトップ UI（`vector-mon.exe`） |
| `crates/vmon-cli` | 検査と書き出しの最小 CLI（`vector-mon-cli.exe`） |

依存: eframe/egui 0.38.1、tiny-skia 0.12、rfd 0.18、arboard 3、serde / serde_json（ここまで Grid-Mon と同じ）、i_overlay 9.5（輪郭の合成用）。ライセンスは tiny-skia が BSD-3-Clause、rfd が MIT、ほかは MIT OR Apache-2.0。

## 実行

```powershell
cargo test --workspace
cargo run --release -p vmon-app
cargo run --release -p vmon-cli -- render examples/recipes/gear.json --svg gear.svg --png gear.png --size 256
cargo run --release -p vmon-cli -- render examples/recipes/folder_add.json --outline-svg folder_add-outline.svg
```

設定と自動保存は `%APPDATA%\Vector-Mon\` に置きます。

## 操作

- ホイール: カーソル位置でズーム / 中ボタンドラッグ・Space+ドラッグ: パン / 中ボタンダブルクリック: 表示リセット
- クリック: 図形を選択。図形をドラッグ: 移動。四角い点（代表点）をドラッグ: 点・大きさ・半径・角度を変更
- スナップは 0.5（上部で変更、Alt を押している間はなし）
- 橙の点・欄は式で決まっている値です。ドラッグでは書き換えません（インスペクタの「数値に固定」で外せます）
- **Shift+ドラッグ**（またはツール帯の「パラメータ調整」をオン）: 式の元になっているパラメータを動かします。式は残るので、同じパラメータを使う図形やミラー先も一緒に追従します
- 作図ツール: V 選択 / L 直線 / R 矩形 / C 円。キャンバスをドラッグして大きさを決めます（値は数値。あとで式に書き換えられます）
- Ctrl+D: 複製、矢印キー: 選択図形を 0.5 ずつ移動（Shift で 1）
- 図形の id を変えると、式・拘束・モディファイアの参照も書き換えます
- 拘束一覧の行にマウスを乗せると、参照している図形（黄）と点（丸）をキャンバスで示します
- 拘束の行の「式に」: その関係を式（`@lens.cx` など）に書き換えて、ソルバーなしで常に満たす構造にします（拘束は確認用に残ります）
- モディファイア欄: ミラー・回転配列・引き算・交差を追加・編集します。引き算は「型の図形」の覆う範囲（＋すき間）で切り抜きます。型の図形は描かれず、桃色の破線で示されます
- 書き出し: 通常の SVG（基本要素＋mask）と、輪郭 SVG（線を輪郭にし切り抜きと合成した 1 本のパス）。表示メニューの「合成後の輪郭」で輪郭 SVG の形をキャンバスに重ねられます
- Ctrl+Z / Ctrl+Y: 元に戻す / やり直す、Ctrl+S: 保存、Ctrl+O: 開く、Delete: 選択中の図形を削除

## AI と使う

[docs/recipe-guide.md](docs/recipe-guide.md) をチャット AI に渡すと、レシピ JSON を返すようになります
（アプリの「AI → チャット AI 向けの説明書をコピー」と同じ中身）。返答は「AI → AI の返答を貼り付けて適用」にそのまま貼れます。

## サンプル

`examples/recipes/`: フォルダ（`folder.json`）、虫眼鏡（`magnifier.json`）、歯車（`gear.json`、回転配列）、家（`house.json`、左右ミラー）、フォルダに追加（`folder_add.json`、引き算ですき間を空けたバッジ）。
