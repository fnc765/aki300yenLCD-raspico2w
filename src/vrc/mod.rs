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
//! - `layouts`: 次の画面の案 (居場所と人数、移ってからの時間、ログイン通知)
//! - `clean`: `vrc_friends` の画面 (3×2 の 6 人、各マスの地にワールドの絵)
//! - `store`: フラッシュに置くログインとアイコンの形 (`flash_store` が読み書きする、ファームだけ)
//! - `ws` / `pipeline`: WebSocket と、そこに届くフレンドのお知らせ
//! - `png`: アイコンの PNG を少しずつ読んで縮める

/// api / pipeline 共通の TLS 公開鍵。更新方法は docs/vrc-friends.md。
pub fn tls_verify() -> reqwless::client::TlsVerify<'static> {
    reqwless::client::TlsVerify::Certificate {
        ca: include_bytes!("vrchat.p256"),
        cert: None,
        key: None,
    }
}

pub mod api;
pub mod clean;
pub mod design;
pub mod flash_store;
pub mod json_scan;
pub mod layouts;
pub mod pipeline;
pub mod png;
pub mod screen;
pub mod store;
pub mod ws;
