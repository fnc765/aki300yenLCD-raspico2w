# VRChat フレンドの常時表示 (`vrc_friends`)

`vrc_friends` は、VRChat のお気に入りフレンドのうちオンラインの人を、アイコン付きのタイルで出し続ける bin です。
`vrc_probe` (1 回だけ取る試作、[vrc-probe.md](vrc-probe.md)) を常用向けにしたものです。USB で書く (OTA 無し)。

## 動き

1. SD の `WIFI.TXT` で Wi-Fi に接続 (`ticker` と同じ書き方)。時刻を合わせ、SD 上の証明書を検証する。
2. data 区画の最後のセクタにログイン (認証クッキーと表示名) があれば使う。無ければ LCD に QR を出し、
   スマホで承認してもらって保存する (`/auth/device/code` → `/auth/device/status`)。
   `GET /auth/user` が 401 なら保存を消して QR に戻る。
3. `GET /favorites?type=friend` (100 件ずつ) と `GET /auth/user/friends?offline=false` (50 件ずつ) で一覧を作る。
   30 分ごと、pipeline が 1 分以上切れたあと、pipeline のメッセージが大きすぎたときに読み直す。
4. `wss://pipeline.vrchat.cloud/?authToken=…` (`GET /auth` の `token`) で friend-online / active / offline /
   location / update を受け、すぐ一覧に反映する。60 秒黙っていれば ping、さらに黙っていればつなぎ直す
   (5〜120 秒で倍々に待つ)。Wi-Fi が 30 秒戻らなければ Wi-Fi からやり直す。
5. アイコン: `userIcon` → `profilePicOverrideThumbnail` → `currentAvatarThumbnailImageUrl` の順に選び、
   `api.vrchat.cloud` の画像は `/image/file_…/<版>/128` を取る (リダイレクトは 3 回まで。クッキーは
   `api.vrchat.cloud` にだけ送る)。PNG を 40×40 に縮め、data 区画のセクタ 1〜(最後-1) にキャッシュする
   (1 枠 3328 B、最大 64 枠、古いものから上書き)。PNG 以外 (JPEG など) は頭文字の丸になる。
6. ワールド名は `GET /worlds/{id}` で少しずつ取り、24 件まで覚える。
7. 画面はタイル (6 人ずつ、8 秒ごとにページを送る)。ヘッダの点は pipeline の状態 (つながっている / つなぎ中 / 切れている)。

REST の要求の間は最低 1.5 秒 + ゆらぎ (0〜1 秒) をあける。
QR 承認確認は 10、20、40、60 秒と間隔を延ばし、サーバー指定の最短間隔が長ければそちらを使う。
未承認のまま QR が更新されても間隔を戻さない。ボタン操作は不要。
HTTP 429 の場合は数値の Retry-After と 1、2、4、8、15 分のバックオフの長い方を適用し、
QR の寿命を超える場合は直ちに QR を消す。制限中の再起動で RAM の待機期限が消えるので、電源を維持する。

## ボタン (`board-s12` だけ)

| 操作 | 動き |
|------|------|
| GP7 を短く押す | 次のページ |
| GP7 を 3 秒押す | ログアウト (`PUT /logout`、フラッシュの保存を消して QR に戻る) |

S11 までの基板は GP7 が LCD の線なのでボタンはありません。ログアウトしたいときは `picotool erase` で
data 区画を消すか、VRChat の Web でセッションを切ってください (次に 401 を受けて QR に戻ります)。

## フラッシュの使い方 (data 区画)

| 場所 | 中身 |
|------|------|
| セクタ 0 | `ticker` の設定 (触らない) |
| セクタ 1〜(最後-1) | アイコンのキャッシュ (`src/vrc/store.rs` の `IconSlot`) |
| 最後のセクタ | ログイン (`TokenRecord`、"VRCT"、CRC 付き) |

認証クッキーは平文で入っています (Wi-Fi のパスワードと同じく `picotool` で読めます)。

## RAM

フレームバッファ 2 面で 225 KB。PNG の展開 55 KB、REST と pipeline の TLS バッファが各 30 KB 強、一覧 25 KB ほど。
お気に入りの ID は 64 bit のハッシュで持つ (`api::user_key`)。`.bss` は約 470 KB で、スタックに 45 KB ほど残る
(`llvm-size -A` で確かめる)。

スタック: 大きな future (各ループ、TLS を含む呼び出し) は `noinline` で包み、poll のフレームを重ねない。
`scripts/stack-report.py` の最深経路はS12 版で約 38 KB (スタック領域 48 KB、静的推定)。包む前は 57 KB で溢れ、実機は
「ログインを確かめてる…」のまま固まった。MSPLIM を設定し、panic / HardFault / スタック溢れは記録してリセットする。
次の起動の最初の画面に「前回止まって再起動した」と理由を 5 秒出す。

## ファイル

| ファイル | 中身 |
|----------|------|
| `src/bin/vrc_friends.rs` | 接続、ログインの保存、pipeline と REST と画面とボタンの並行処理 |
| `src/vrc/design.rs` | タイル (と、試した一覧・スポットライト) の描画 |
| `src/vrc/pipeline.rs` | pipeline のメッセージ (二重に JSON になった content) の読み方 |
| `src/vrc/ws.rs` | WebSocket のハンドシェイクとフレーム |
| `src/vrc/png.rs` | 少ない RAM で PNG を読んで 40×40 にする |
| `src/vrc/store.rs` / `flash_store.rs` | ログインとアイコンのフラッシュ上の形と読み書き |

テストは `tools/ticker-tests` (`vrc_live_tests.rs`、`vrc_tests.rs`)。

## 試し方

```
cargo build --release --bin vrc_friends                        # S11 までの基板
cargo build --release --bin vrc_friends --features board-s12    # S12 以降の基板
picotool load -f -v -x target/thumbv8m.main-none-eabihf/release/vrc_friends
```

## ticker との切り替え

切り替えの仕組みは無く、別の bin として USB で書く (ticker の OTA には載せない)。

- 入れる: `picotool load -f -v -x vrc_friends.elf` (S12 以降は `vrc_friends_s12.elf`)。今起動していない方の
  A/B 区画に入り、1 回だけ FLASH_UPDATE でそちらが起動する。
- 戻す: Release の `ticker-plain.uf2` を同じく `picotool load -f -v -x` で書く。
- 電源を入れ直したときにどちらの区画が起動するかは IMAGE_DEF の版数で決まる。今は ticker と同じ版数
  (Cargo の version を共有) なので確実ではない ([ota-setup.md](ota-setup.md))。
- `vrc_friends` を書いた区画は、ticker の OTA で前の版が残っていた区画を上書きする。
- data 区画は共存できる: ticker はセクタ 0 だけ (`persist`、Wi-Fi の写しと入れない版)、`vrc_friends` はセクタ 1〜最後。
- WATCHDOG の SCRATCH1 を両方が使う (ticker は連続異常終了の回数、`vrc_friends` は再起動が続いた回数)。
  切り替えた直後に ticker の回数が 0 に戻ることがある。

## TLS と鍵の更新

本体に USERTrust ECC Certification Authority のルート証明書を組み込む
(`vrc-trust/usertrust-ecc.der`、SHA-256 `4ff460d54b9c86dabfbcfc5712e0400d2bed3fbc4d4fbdaa86e06adcd2a9ad7a`)。
SD のルートにある `VRCTLS.BIN` (12,296 バイト) には API と pipeline の証明書チェーンだけを保存する。
SD の CRC は破損の検出用。起動時に SNTP で時刻を取得し、両ホストの署名チェーン、用途、DNS 名、有効期間を
webpki で検証する。時刻源は未認証。失効情報 (OCSP / CRL) は取得しない。

初回、期限切れ、破損時、または通常接続で署名が合わなかったときは、両ホストに TLS 接続して
証明書と CertificateVerify 署名を確認する。HTTP 要求や Cookie 送信は行わない。新しい内容を SD に保存し、
読み戻して検証後に再起動する。SD の読み書きには pipeline の TLS 受信バッファを再利用する。
時刻取得や更新に失敗した場合はログイン前に止まり、60 秒後に再試行する。
通常通信では各ホストの P-256 公開鍵で TLS 1.3 の CertificateVerify 署名を検証し、
どちらかのチェーンが期限を迎えると再起動して更新する。CA の変更や未対応の鍵方式への移行には FW 更新が必要。
API 以外の画像 CDN への匿名 GET は鍵の固定対象外で、Cookie を送らない。

試作用の `vrc_probe` は引き続き `src/vrc/vrchat.p256` の固定鍵を使う。
この鍵の更新時は、信頼できる PC で両ホストについて以下を実行する。証明書とホスト名の検証に成功し、
両方とも prime256v1 で、取り出した鍵が同じと確認してから鍵ファイルを置き換え、再ビルドする。

```bash
set -eo pipefail
for h in api.vrchat.cloud pipeline.vrchat.cloud; do
    openssl s_client -connect "$h:443" -servername "$h" -verify_hostname "$h" -verify_return_error </dev/null |
        openssl x509 -pubkey -noout > "$h.pub"
    openssl pkey -pubin -in "$h.pub" -text -noout | grep 'ASN1 OID: prime256v1'
    openssl pkey -pubin -in "$h.pub" -outform DER | tail -c 65 > "$h.p256"
done
cmp api.vrchat.cloud.p256 pipeline.vrchat.cloud.p256
```

`vendor/embedded-tls` は crates.io の 0.18.0。変更は `src/pki.rs` の固定鍵処理と
`src/connection.rs` の署名確認、証明書の参照を検証側へ公開する変更。reqwless 0.14 の Certificate.ca に非圧縮公開鍵を渡す。
ライブラリ更新時はこの差分と、正しい鍵で接続でき、別の鍵なら失敗することを確かめる。

## 実機での確かめ方

USB reset interface の vendor IN (0xc1, request 0x53, index 0, 4 bytes) から進捗だけを読める。
先頭バイトは 1=SD、2=Wi-Fi、3=コード取得または待機、4=QR、5=認証確認、6=一覧取得中、
7=表示済み、8=表示済みかつ pipeline 接続、9=エラー。続く 2 バイトはリトルエンディアンで
QR の残り秒数、表示中のオンライン件数、またはエラー分類 (1=TLS、2=DNS、3=その他) を示す。


USB シリアル (CDC ACM) は標準で有効。Linux では `/dev/serial/by-id/` の VRChat friends を選ぶ。
`picotool` のリセット用 interface は残し、USB PID は 000a になる。起動からの秒数、要求番号、
宛先の種類、送信開始、HTTP ステータス、数値のレート制限ヘッダー、429 の種別、同期件数を記録する。
`start` は接続試行、`send` は TLS 接続後の送信呼び出し、`HTTP` は実際に応答を受けたことを示す。
送信失敗や未接続時のログ欠落があり得る。認証情報や URL、各人の名前、応答本文は出さない。

物理 UART も使う場合は `cargo build --release --bin vrc_friends --features vrc-uart` で
S12 用 UART0 TX を追加する。GP0 と I²C0 は共用なので、I²C 機器のない構成で使う。
3.3 V の USB-UART 変換器の RX を GP0 に、GND 同士を接続。115200 bps、8N1。受信操作はない。


## まだ確かめていないこと

- アイコンの取得 (リダイレクト先が TLS 1.3 で話せるか、画像が PNG で来るか) は実機で確かめる。
- pipeline のメッセージの大きさ (10 KB を超えると読み直しになる)。

## 次にやること (TODO)

- 自分が今いるワールドと、その人数を出す。
- フレンドがログインしたときの通知をわかりやすくする。
- ワールドに移ってからの時間を出す。
- 版数を ticker とずらし、電源を入れ直したときにどちらが起動するか決まるようにする。
