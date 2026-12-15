//! VRChat のフレンドのオンライン表示 (試作、`vrc_probe`)
//!
//! VRChat の API は非公式 (VRChat はサポートしない)。仕様はコミュニティの
//! <https://github.com/vrchatapi/specification>、流れは VRCX (QR ログイン、フレンド一覧) にならう。
//! 設計と注意点はプロジェクトの `aki300yen/vrchat-friends/design.md` と docs/vrc-probe.md。
//!
//! - `json_scan`: 大きな応答を流しながら読む
//! - `api`: 応答の解釈、要求の組み立て (純粋、ホストでテストする)
//! - `screen`: 画面 (純粋、ホストで見本の画像を作る)
//! - `design`: 常時表示版の画面 (アイコン付き、3 案)

pub mod api;
pub mod json_scan;
pub mod design;
pub mod screen;
