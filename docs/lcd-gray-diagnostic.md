# S18 固定グレーのRAM診断

横縞・ちらつきを調べるため、400×96の同じ画素を繰り返し走査する。
初期化時の1回だけBACKからFRONTへコピーし、以後は `present()` を呼ばない。
SDカードは選択解除し、SDアクセスとWi-Fiタスクを起動しない。
中央の72行は一様なRGB565 `0x8410`。上端に比較条件、下端に診断条件を固定表示する。

- A `BASELINE`: 通常版と同じ同期プログラム・分周比で、分周器位相を明示リセットしない。
- B `PHASE RESET`: 同じ表示・分周比で、2つの分周器をPIO有効化と同時に位相0へリセットする。

Bは同期タイミングの比較実験であり、修正済みという意味ではない。
2つのPIOは分周比が異なるため、NCLKとHSYNC/VSYNCの実際の相対タイミングは別途検証が必要。
起動し直すとAの初期位相は変わり得る。A/Bとも複数枚の撮影を比較する。

## ビルドと確認

```powershell
cargo build --release --bin lcd_gray_test --features lcd-flicker-ram
# 出力をgray-a.elfとして保存する
cargo build --release --bin lcd_gray_test --features lcd-flicker-phase-reset
# 出力をgray-b.elfとして保存する
```

このfeatureはRAM専用メモリ配置になるので、必ず `--bin lcd_gray_test` と一緒に指定する。
通常のtickerやOTA配布では指定しない。
`tools/ui-sim` の `lcd-gray --out <dir>` で本体と同じ描画コードからA/BのPNGを生成できる。

```powershell
python scripts/check-ram-elf.py .local/lcd-gray-20261027/gray-a.elf
scripts/load-lcd-gray.ps1 -Serial '16桁のPicoシリアル' -Elf .local/lcd-gray-20261027/gray-a.elf -Backup .local/lcd-gray-20261027/before-a.bin
```

ローダーはELFの全ロード先がSRAM内であること、対象シリアル、書き込み前の4MiBフラッシュバックアップを確認する。
`picotool load -v -x` でRAMの読み戻し検証と起動を行う。UF2やフラッシュ書き込みには変換しない。
USBの `WEB_ACCESS` 問い合わせには `LCD_GRAY_STATUS` を返す。

`LCD_GRAY` ログの `unchanged=true` は全FRONT画素のチェックサムが起動時から変わっていないこと、
`updates=0` は診断の開始後に画面コピーを呼ばないことを示す。DMAエラーも記録する。
`txstall_bits` は直近約1秒にTX FIFO空待ちが発生したSMのビットであり、回数ではない。
初回は起動前の空待ちも含むため、2回目以降を比較する。

## 撮影

上端のA/Bラベル、中央のグレー領域、LCD外枠を含める。
同じカメラ位置・シャッタースピード・ISO・フォーカスで複数枚ずつ撮影し、
中央の縞が固定なのか、場所や明暗が変わるのかを比べる。
高速シャッターの静止画だけではリフレッシュレートや電気的な同期条件の正常性は確定しない。

固定グレーでも横縞が残る場合、変化するUI描画を必要条件から外せる。
この診断はSD/Wi-Fiも止めるため、症状が消えただけで更新コピー単独の原因とは断定しない。

## 通常版へ戻す

RAM診断なので、電源を入れ直すとフラッシュに残っている通常版へ戻る。
USBから戻す場合は、同じシリアルを確認して `picotool reboot -u --ser <serial> -f`、
続いて `picotool reboot -a --ser <serial>` を行う。
診断は `explicit_buy` を呼ばず、ウォッチドッグはmainループとLCDフレームの進行があるときだけ延長する。
