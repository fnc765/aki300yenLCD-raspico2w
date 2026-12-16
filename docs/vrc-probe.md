# VRChat フレンド表示の試作 (`vrc_probe`)

`vrc_probe` は、Pico 2 W 単体で VRChat の API に届くかを確かめる試験用 bin です。
LCD に QR を出し、スマホで読んで vrchat.com で承認すると、この端末に VRChat のログインが渡ります。
お気に入りのフレンドのうちオンラインの人を 1 回だけ読み、表示したらすぐログアウトします。

- パスワードも 2FA コードもこの端末は扱いません (VRChat のデバイスコード ログイン。VRCX の QR ログインと同じ仕組み)。
- ログインのクッキーは RAM にだけ置き、SD にもフラッシュにも保存しません。終わると `PUT /logout` で無効にします。
- OTA の経路は持ちません (`wifi_status` と同じく USB で書く試験用。Release の manifest には載せません)。

## 画面

1. `api.vrchat.cloud に接続中 (TLS 1.3)…` — `GET /config` (ログイン不要) で TLS と HTTP が通るかを見る
2. 左に QR、右に「スマホで QR を読んで / vrchat.com で承認してね / コード XXXXXXXX 残り m:ss」。
   QR はコード入りの URL (`verificationUrlComplete`)。読めないときは右に出ている URL を開いてコードを入れる。
   5 分で切れたら新しいコードを出し直す。
3. 承認されると、お気に入り (`GET /favorites?type=friend`、100 件ずつ) とオンラインのフレンド
   (`GET /auth/user/friends?offline=false`、50 件ずつ) を読み、`PUT /logout` してから結果を出す:
   - 見出し: `オンライン N人 / お気に入り M人  (自分の表示名)`
   - 3 列 × 4 行。点の色はステータス (青 Join Me、緑 Online、橙 Ask Me、赤 Busy)。
     塗りつぶしはゲーム内、枠だけは Web / スマホだけ。入りきらない分は「ほか N人」。
4. 失敗したら赤い見出しと理由 (HTTP の番号や VRChat の error.message) を出し、60 秒後にやり直す。

画面の見本はホストのテストで作れます:

```
cd tools/ticker-tests && VRC_PREVIEW_DIR=/tmp/vrc cargo test vrc
# /tmp/vrc/login.ppm, result_many.ppm, result_few.ppm, result_none.ppm, error.ppm
```

## 作り

| 部品 | 中身 |
|---|---|
| `src/vrc/json_scan.rs` | 流しながら読む JSON の字句解析 (キーと値を 1 つずつ渡す)。フレンド一覧は数十 kB になるので丸ごとは持たない |
| `src/vrc/api.rs` | 応答の解釈 (デバイスコード、承認の状態、お気に入り、フレンド、エラー) と要求の組み立て。純粋でホストでテストする |
| `src/vrc/screen.rs` | 400×96 の画面。東雲 14 px、QR は `qrcodegen-no-heap` (Version 8 まで、誤り訂正 M) |
| `src/bin/vrc_probe.rs` | Wi-Fi、TLS (reqwless + embedded-tls、TLS 1.3)、ログインの流れ、描画 |

- User-Agent は `aki300yenLCD-vrc-probe/<版> https://github.com/fnc765/aki300yenLCD-raspico2w` (VRChat が求める「アプリ名/版 連絡先」)。
- 呼び出しの間は 1.5 秒 + 0〜1 秒のゆらぎ、承認待ちは `interval` 秒ごと。429 や `slow_down` で 5 秒ずつ延ばす。
- API の TLS 署名は固定した公開鍵で検証します。鍵の更新手順は [vrc-friends.md](vrc-friends.md) を参照してください。

## 基板の違い (`board-s12`)

KiCad の S12 以降 (S16、S18 を含む) の基板は配線が違うので、`--features board-s12` でビルドします。

| 信号 | S11 まで (既定) | S12 以降 (`board-s12`) |
|---|---|---|
| SD DAT0 (MISO) | GP0 | GP19 (Pico パッド 25) |
| SD CS / CMD / CLK | GP26 / GP27 / GP28 | 同じ |
| LCD | RGB666 (GP2〜GP19) | RGB565 (B5〜B1 = GP2〜GP6、G = GP8〜GP13、R5〜R1 = GP14〜GP18)。B0 / R0 は配線なし |
| GP7 | LCD B0 | ボタン (`vrc_probe` は使わない) |
| GP0 / GP1 | SD DAT0 / 空き | I2C0 (`vrc_probe` は使わない) |
| NCLK / HSYNC / VSYNC | GP20 / GP21 / GP22 | 同じ |

`board-s12` では LCD の PIO に GP7 と GP19 を渡さず、出力にもしません。走査ワードの形 (18 bit) は同じで、
B0 と R0 の 2 bit はどこにも出ません。いまこの feature に対応しているのは `vrc_probe` と `vrc_friends` だけです
(他の bin は `--features board-s12` ではビルドできない)。

## 試し方

`picotool load` は ELF をそのまま書けます。今の区画と反対側に入り、1 回だけ FLASH_UPDATE で起動します。

```
cargo build --release --bin vrc_probe                        # S11 までの基板
cargo build --release --bin vrc_probe --features board-s12    # S12 以降の基板
picotool load -f -v -x target/thumbv8m.main-none-eabihf/release/vrc_probe
```

SD の `WIFI.TXT` は `ticker` と同じものを使います。戻すときは Release の `ticker-plain.uf2` を
`picotool load -f -v -x` で書きます (版数が同じだと電源の入れ直しでどちらが起動するかは版数次第。
[ota-setup.md §4.4 の注意](ota-setup.md))。

## この先 (常用版に向けて)

設計の全体と調べたことは別にまとめた。主な残り: pipeline (WebSocket) で変化を受け取る、
クッキーを data 区画に保存して再起動後も使う (漏れたときの扱いを含む)、ワールド名、OTA を持たせるか。
