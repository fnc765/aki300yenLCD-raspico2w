# VRChat フレンドの常時表示 (`vrc_friends`)

`vrc_friends` は、VRChat のお気に入りフレンドのうちオンラインの人を、アイコンとワールドの絵付きで出し続ける bin です。
`vrc_probe` (1 回だけ取る試作、[vrc-probe.md](vrc-probe.md)) を常用向けにしたものです。USB で書く (OTA 無し)。

## 動き

1. SD の `WIFI.TXT` で Wi-Fi に接続 (`ticker` と同じ書き方)。時刻を合わせ、SD 上の証明書を検証する。
2. 保存したログイン (認証クッキーと表示名) を読み、再利用する。無ければ LCD に QR を出し、
   スマホで承認してもらって保存する (`/auth/device/code` → `/auth/device/status`)。
   `GET /auth/user` が 401 なら保存を消して QR に戻る。
3. `GET /favorites?type=friend` (100 件ずつ) と `GET /auth/user/friends?offline=false` (50 件ずつ) で一覧を作る。
   ゲーム中の人だけを表示する。Web / スマホだけの利用は人数に含めず、ログイン通知も出さない。スマホでゲームに参加中なら表示する。
   30 分ごと、pipeline が 1 分以上切れたあと、pipeline のメッセージが大きすぎたときに読み直す。
4. `wss://pipeline.vrchat.cloud/?authToken=…` (`GET /auth` の `token`) で friend-online / active / offline /
   location / update と、自分の居場所の `user-location` を受け、すぐ一覧に反映する。60 秒黙っていれば ping、さらに黙っていればつなぎ直す
   (5〜120 秒で倍々に待つ)。Wi-Fi が 30 秒戻らなければ Wi-Fi からやり直す。
5. アイコンは `iconUrl` (旧 `userIcon`) → `profilePicOverrideThumbnail` → `currentAvatarImageUrl` (旧 `currentAvatarThumbnailImageUrl`) の順に選ぶ。
   `api.vrchat.cloud` の画像は `/image/file_…/<版>/128` を取る (リダイレクトは 3 回まで。クッキーは
   `api.vrchat.cloud` にだけ送る)。PNG を 40×40 に縮め、data 区画のセクタ 1〜(最後-1)、または SD にキャッシュする
   (1 枠 3328 B、最大 64 枠、古いものから上書き)。PNG 以外 (JPEG など) は頭文字の丸になる。
6. ワールド名とサムネイル (`thumbnailImageUrl`) は `GET /worlds/{id}` で少しずつ取り、22 件まで覚える。
   サムネイルはアイコンと同じく `/image/…/128` を取り、真ん中を 40×40 に縮めてアイコンと同じ置き場にキャッシュする。
7. インスタンスの人数と定員は `GET /instances/{location}` (`n_users`、無ければ `userCount`、`capacity`) を
   3 分ごとに読み直す (12 件まで)。自分の居場所は `GET /auth/user` の `location` (空なら `presence.world` +
   `presence.instance`) と pipeline の `user-location` から。
8. 画面は 3×2 の 6 人ずつ (`clean::CleanLayout::Grid6Thumb`、8 秒ごとにページを送る)。
   - 各マス: アイコン、名前、滞在時間、ワールド名、インスタンスの人数/定員。
     滞在時間は端末がその場所を初めて確認した時点からの経過。起動前の入室時刻は分からないので初回は 0m から始める。
     再同期しても同じ場所なら継続し、別のインスタンスに移ればリセットする。非公開なら非公開状態の継続時間。
     移動中は滞在時間を出さない。
     地はそのワールドのサムネイルを暗くしたもの (取れていなければ無地)。自分と同じインスタンスの人は左端の水色の線と水色のワールド名。
     名前が黄色の人は、ログインして 10 分以内。
     滞在時間は濃紺の地に白字。表示が 0m〜5m なら黄色の地に変える。インスタンスの人数が 1 人のときは人数をミント色で強調し、人数が不明なときは強調しない。
   - お気に入りが誰もオンラインでないとき: 起動してから見た中で最近オフラインになった人 (6 人まで、新しい順) を、
     VRChat のフレンド一覧のオフラインのように白黒のアイコン、灰色の輪と点、「オフライン」とその後の時間で並べる。
     1 人も知らなければ灰色の人の丸と「お気に入りの人はみんなオフライン」。
   - 見出し: 左に時計と日付 (日本時間)、自分の前回ログインからの時間 (`GET /auth/user` の `last_login`。
     起動時と読み直しのたびに読む。入りきらなければ出さない)。右にページの点、人と緑の点の絵とゲームの中のフレンドの数、
     pipeline の接続状態 (緑の `LIVE`、接続中は黄の `WAIT`、接続失敗が続けば赤の `OFF`) と稼働表示。
     右端の 3 本のうち長い棒が毎秒移動する。表示ループの動作を示し、接続状態とは独立。棒だけの更新では SD や API を読まない。
     時計は認証した API の応答の `Date` ヘッダで毎回合わせ直し、分が変わったら描き直す。最初の応答までは時計を出さない。
   - 字は Noto Sans CJK JP のアンチエイリアス (本文 Regular 14 px、通知の名前 Bold 24 px、ワールド名と小さな数字は 11 px。
     ワールド名の英数字は小さい字の表を使い、日本語などは本文の字を縮める。
     `src/font/noto.rs`、表は `fonts/noto-sans-cjk/`)。通知の名前の漢字は大きな表に無いので、本文の字を拡大して描く。
   - フレンドがゲームに入ると (friend-online)、スマホの通知のような角の丸い札を 6 秒出し
     (`clean::draw_login_popup`)、10 分間名前を黄色にする。札は下の画面を少し暗くして上から降りてきて止まり、
     最後は上へ戻る (移動中は 33 ms 間隔を目標に描き直し、ページは送らない)。中身は左にアイコン、右に大きな名前と「いま」、
     その下に「ログインしたよ」と居場所と人数。札の地は暗い色に、そのワールドの絵を滑らかに伸ばしてうっすら混ぜたもの。
     通知待ちのアイコンを先に取得し、画像が読めた人から表示する。頭文字だけの通知は出さない。
     取得待ちの間も一覧を更新する。ゲームを終了した人と待ち時間が 60 秒に達した人はキューから外す。
     ボタンを短く押すと閉じる。起動直後の一覧の人には出さない。

REST の要求の間は最低 1.5 秒 + ゆらぎ (0〜1 秒) をあける。
QR 承認確認は 10、20、40、60 秒と間隔を延ばし、サーバー指定の最短間隔が長ければそちらを使う。
未承認のまま QR が更新されても間隔を戻さない。ボタン操作は不要。
HTTP 429 の場合は数値の Retry-After と 1、2、4、8、15 分のバックオフの長い方を適用し、
QR の寿命を超える場合は直ちに QR を消す。制限中の再起動で RAM の待機期限が消えるので、電源を維持する。

## ボタン (`board-s12` だけ)

| 操作 | 動き |
|------|------|
| GP7 を短く押す | 次のページ (ログインの札が出ていれば閉じる) |
| GP7 を 3 秒押す | ログアウト (`PUT /logout`、保存を消して QR に戻る) |

S11 までの基板は GP7 が LCD の線なのでボタンはありません。ログアウトしたいときは `picotool erase` で
data 区画を消すか、VRChat の Web でセッションを切ってください (次に 401 を受けて QR に戻ります)。

## ログインの保存

data 区画がある場合は本体の最後のデータセクタ、ない場合は SD ルートの `VRCAUTH.BIN` (256 B) を使う。
QR 承認後に保存して読み戻し、次の起動で `GET /auth/user` により有効性を確認する。
Wi-Fi の再接続、通信エラー、429 では保存を消さない。ログアウトまたは 401 で消去する。
保存に失敗した場合は USB に `login save failed` と表示し、現在の電源が入っている間は RAM の内容を使う。

**認証クッキーは平文。** SD やそのコピーを共有しないこと。端末を譲る前にはログアウトする。
証明書用の `VRCTLS.BIN` にログイン情報は含まれない。

## 画像キャッシュ

data 区画がなければ SD のルートに `VRCIMG.BIN` を自動作成する。アイコンとワールドの背景は
40×40 の RGB565 で、見出し込み 3,328 B × 最大 64 枠 (208 KiB)。起動時に CRC を確認して使える画像を再利用する。
描画中は 1 人分ずつ読み、次のマスで同じバッファを使う。画像がない間や取得に失敗したときは頭文字と無地の背景になる。
通知の表示中は REST の次の処理を待たせ、PNG 展開用の 32 KiB を再利用する。最大 7 人分のアイコンと背景の中央 16 行を保持し、
同じ画像を毎フレーム SD から読み直さない。移動中は背景を最近傍で拡大し、静止時に通常の補間と影を戻す。
画像だけを消すには、電源を切ってから `VRCIMG.BIN` を削除する。Cookie や証明書のファイルはそのままでよい。

USB ログの `image cache slots` は使用可能な枠数、`cached` は起動時に読めた枚数。
`draw page=… avatars=… backgrounds=… timers=…` はページごとのアイコン、背景、滞在時間の描画件数。
`image decode failed` が出たときは形式やサイズを確認する。

## フラッシュの使い方 (data 区画)

| 場所 | 中身 |
|------|------|
| セクタ 0 | `ticker` の設定 (触らない) |
| セクタ 1〜(最後-1) | アイコンのキャッシュ (`src/vrc/store.rs` の `IconSlot`) |
| 最後のセクタ | ログイン (`TokenRecord`、"VRCT"、CRC 付き) |

認証クッキーは平文で入っています (Wi-Fi のパスワードと同じく `picotool` で読めます)。

## RAM

フレームバッファ 2 面で 225 KB。PNG の展開 55 KB、REST と pipeline の TLS バッファが各 30 KB 強、一覧 25 KB ほど。
お気に入りの ID は 64 bit のハッシュで持つ (`api::user_key`)。ワールド (22 件、サムネイルの URL 付き) とインスタンスの表 (12 件) を足して、S12 版ではスタックに 50,656 B 残る
(`llvm-size -A` で確かめる)。

スタック: 大きな future (各ループ、TLS を含む呼び出し) は `noinline` で包み、poll のフレームを重ねない。
`scripts/stack-report.py` の最深経路は S12 版で割り込み等を含めて 39,072 B (推定余裕 11,584 B。10 KB を割らないこと)。包む前は 57 KB で溢れ、実機は
「ログインを確かめてる…」のまま固まった。MSPLIM を設定し、panic / HardFault / スタック溢れは記録してリセットする。
次の起動の最初の画面に「前回止まって再起動した」と理由を 5 秒出す。

## フラッシュ (プログラム)

1 スロット 1,920 KiB のうち約 1,821 KiB (S12 版の `llvm-size` で 1,864,732 B)。字の表が約 480 KB
(東雲 218 KB の代わり)。残りは約 99 KiB。

## ファイル

| ファイル | 中身 |
|----------|------|
| `src/bin/vrc_friends.rs` | 接続、ログインの保存、pipeline と REST と画面とボタンの並行処理 |
| `src/vrc/clean.rs` | 今の画面 (3×2、ワールドの絵の地) |
| `src/vrc/layouts.rs` | 見出しの帯の知らせ、小さな数字、人数と時間の書き方 (と、試した案) |
| `src/vrc/design.rs` | アイコンの丸などの部品 (と、前のタイルの画面) |
| `src/vrc/pipeline.rs` | pipeline のメッセージ (二重に JSON になった content) の読み方 |
| `src/vrc/ws.rs` | WebSocket のハンドシェイクとフレーム |
| `src/vrc/png.rs` | 少ない RAM で PNG を読んで 40×40 にする |
| `src/font/noto.rs` / `fonts/noto-sans-cjk/` | 画面の字 (Noto Sans CJK JP の表、`tools/ui-sim/gen_notofont.py` で作る) |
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

USB reset interface の vendor IN (0xc1, request 0x53, index 2, 4 bytes) から進捗だけを読める。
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


S12 の data 区画なし構成では、初回承認で `login saved to SD` が出た後に再起動し、
`saved login=true` → `auth/user` の HTTP 200 → pipeline の HTTP 101 → 一覧同期を確認した。
このとき `device/code` は発行されない。人数を取得できた場合は `instance count available=true` が出る。

S12 でアイコンとワールドの PNG 取得、SD 保存、再起動後の再利用、描画件数を USB で確認した。
`avatar sources` は一覧から画像 URL を取得できた人数、`popup avatar ready` は通知用の画素を読み込めた印、`popup frames` は静止時も含めた通知の描画回数。

## まだ確かめていないこと

- 自分の居場所: `GET /auth/user` の `presence` と pipeline の `user-location` の中身 (VRCX の説明に合わせただけ)。
  見出しには出さないが、同じインスタンスのフレンドの水色の印に使う。
- `last_login` が、この端末の API の呼び出しでは変わらず、ゲームやサイトにログインしたときだけ変わるか。
- pipeline のメッセージの大きさ (10 KB を超えると読み直しになる)。

## 次にやること (TODO)

- 版数を ticker とずらし、電源を入れ直したときにどちらが起動するか決まるようにする。
