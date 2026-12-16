# VRChat フレンドの常時表示 (`vrc_friends`)

`vrc_friends` は、VRChat のお気に入りフレンドのうちオンラインの人を、アイコンとワールドの絵付きで出し続ける bin です。
`vrc_probe` (1 回だけ取る試作、[vrc-probe.md](vrc-probe.md)) を常用向けにしたものです。USB で書く (OTA 無し)。

## 動き

1. SD の `WIFI.TXT` で Wi-Fi に接続 (`ticker` と同じ書き方)。
2. data 区画の最後のセクタにログイン (認証クッキーと表示名) があれば使う。無ければ LCD に QR を出し、
   スマホで承認してもらって保存する (`/auth/device/code` → `/auth/device/status`)。
   `GET /auth/user` が 401 なら保存を消して QR に戻る。
3. `GET /favorites?type=friend` (100 件ずつ) と `GET /auth/user/friends?offline=false` (50 件ずつ) で一覧を作る。
   30 分ごと、pipeline が 1 分以上切れたあと、pipeline のメッセージが大きすぎたときに読み直す。
4. `wss://pipeline.vrchat.cloud/?authToken=…` (`GET /auth` の `token`) で friend-online / active / offline /
   location / update と、自分の居場所の `user-location` を受け、すぐ一覧に反映する。60 秒黙っていれば ping、さらに黙っていればつなぎ直す
   (5〜120 秒で倍々に待つ)。Wi-Fi が 30 秒戻らなければ Wi-Fi からやり直す。
5. アイコン: `userIcon` → `profilePicOverrideThumbnail` → `currentAvatarThumbnailImageUrl` の順に選び、
   `api.vrchat.cloud` の画像は `/image/file_…/<版>/128` を取る (リダイレクトは 3 回まで。クッキーは
   `api.vrchat.cloud` にだけ送る)。PNG を 40×40 に縮め、data 区画のセクタ 1〜(最後-1) にキャッシュする
   (1 枠 3328 B、最大 64 枠、古いものから上書き)。PNG 以外 (JPEG など) は頭文字の丸になる。
6. ワールド名とサムネイル (`thumbnailImageUrl`) は `GET /worlds/{id}` で少しずつ取り、22 件まで覚える。
   サムネイルはアイコンと同じく `/image/…/128` を取り、真ん中を 40×40 に縮めてアイコンと同じ置き場にキャッシュする。
7. インスタンスの人数と定員は `GET /instances/{location}` (`n_users`、無ければ `userCount`、`capacity`) を
   3 分ごとに読み直す (12 件まで)。自分の居場所は `GET /auth/user` の `location` (空なら `presence.world` +
   `presence.instance`) と pipeline の `user-location` から。
8. 画面は 3×2 の 6 人ずつ (`clean::CleanLayout::Grid6Thumb`、8 秒ごとにページを送る)。
   - 各マス: アイコン、名前、移ってからの時間 (端末が移動を見たときだけ)、ワールド名、インスタンスの人数/定員。
     地はそのワールドのサムネイルを暗くしたもの (取れていなければ無地)。自分と同じインスタンスの人は左端の水色の線と水色のワールド名。
     名前が黄色の人は、ログインして 10 分以内。
   - お気に入りが誰もオンラインでないとき: 起動してから見た中で最近オフラインになった人 (6 人まで、新しい順) を、
     VRChat のフレンド一覧のオフラインのように白黒のアイコン、灰色の輪と点、「オフライン」とその後の時間で並べる。
     1 人も知らなければ灰色の人の丸と「お気に入りの人はみんなオフライン」。
   - 見出し: 左に時計と日付 (日本時間)、自分の前回ログインからの時間 (`GET /auth/user` の `last_login`。
     起動時と読み直しのたびに読む。入りきらなければ出さない)。右にページの点、人と緑の点の絵とゲームの中のフレンドの数、
     回る矢印の絵と最後に VRChat からデータを受け取った時刻 (一覧の読み直しか pipeline のメッセージ)、
     pipeline の状態の点 (つながっている / つなぎ中 / 切れている)。自分の居場所は出さない (VRChat 中はこの画面を見ないので)。
     時計は VRChat の応答の `Date` ヘッダで毎回合わせ直し、分が変わったら描き直す。最初の応答までは時計を出さない。
   - 字は Noto Sans CJK JP のアンチエイリアス (本文 Regular 14 px、通知の名前 Bold 24 px、小さな数字 Regular 11 px。
     `src/font/noto.rs`、表は `fonts/noto-sans-cjk/`)。通知の名前の漢字は大きな表に無いので、本文の字を拡大して描く。
   - フレンドがゲームに入る (friend-online) か Web でオンラインになると、スマホの通知のような角の丸い札を 6 秒出し
     (`clean::draw_login_popup`)、10 分間名前を黄色にする。札は下の画面を少し暗くして上から降りてきて止まり、
     最後は上へ戻る (その間は約 30 fps で描き直し、ページは送らない)。中身は左にアイコン、右に大きな名前と「いま」、
     その下に「ログインしたよ」と居場所と人数。札の地は暗い色に、そのワールドの絵を滑らかに伸ばしてうっすら混ぜたもの。
     ボタンを短く押すと閉じる。起動直後の一覧の人には出さない。

要求の間は 1.5 秒 + ゆらぎ (0〜1 秒) をあけ、429 なら 2 分休む。

## ボタン (`board-s12` だけ)

| 操作 | 動き |
|------|------|
| GP7 を短く押す | 次のページ (ログインの札が出ていれば閉じる) |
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
お気に入りの ID は 64 bit のハッシュで持つ (`api::user_key`)。ワールド (22 件、サムネイルの URL 付き) とインスタンスの表 (12 件) を足して、スタックに 36 KB ほど残る
(`llvm-size -A` で確かめる)。

スタック: 大きな future (各ループ、TLS を含む呼び出し) は `noinline` で包み、poll のフレームを重ねない。
`scripts/stack-report.py` の最深経路は約 25 KB (空き 36 KB、余裕 10 KB。これを割らないこと)。包む前は 57 KB で溢れ、実機は
「ログインを確かめてる…」のまま固まった。MSPLIM を設定し、panic / HardFault / スタック溢れは記録してリセットする。
次の起動の最初の画面に「前回止まって再起動した」と理由を 5 秒出す。

## フラッシュ (プログラム)

1 スロット 1,920 KB のうち約 1,640 KB (`llvm-size -A` の `.text` + `.rodata`)。字の表が約 480 KB
(東雲 218 KB の代わり)。残りは約 280 KB。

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

## 実機での確かめ方

ログは defmt の RTT (デバッグプローブが要る)。UART に流す口はまだ無い。

## まだ確かめていないこと

- アイコンの取得 (リダイレクト先が TLS 1.3 で話せるか、画像が PNG で来るか) は実機で確かめる。
- ワールドのサムネイルが `/image/…/128` で PNG として来るか (来なければ無地のまま)。
- `GET /instances/{location}` で人数が取れるか (nonce 付きの居場所をそのまま渡している)。
- 自分の居場所: `GET /auth/user` の `presence` と pipeline の `user-location` の中身 (VRCX の説明に合わせただけ)。
  見出しには出さないが、同じインスタンスのフレンドの水色の印に使う。
- `last_login` が、この端末の API の呼び出しでは変わらず、ゲームやサイトにログインしたときだけ変わるか。
- pipeline のメッセージの大きさ (10 KB を超えると読み直しになる)。

## 次にやること (TODO)

- ログを UART にも流す (実機でのデバッグ用)。
- 版数を ticker とずらし、電源を入れ直したときにどちらが起動するか決まるようにする。
