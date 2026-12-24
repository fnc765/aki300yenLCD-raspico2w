# 固定グレーのRAM診断（旧基板 / S18）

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

S18 は既定の16本出力。S11 以前は `--no-default-features` で18本出力。
GP7 と GP19 はプルアップ入力のまま、GP0 は使用しない。
SD の CS はどちらも High に保つ。基板の自動判別は行わない。

PowerShell でリポジトリのルートから実行する。
A/B と基板ごとにファイルを分ける。診断用のメモリ配置は `lcd_gray_test` だけに適用される。

```powershell
foreach ($board in 'legacy','s18') {
    foreach ($mode in 'A','B') {
        $features = if ($mode -eq 'A') { 'lcd-flicker-ram' } else { 'lcd-flicker-phase-reset' }
        if ($board -eq 's18') { $features += ',board-s12' }
        cargo build --locked --no-default-features --release --target-dir target/gray --bin lcd_gray_test --features $features
        if ($LASTEXITCODE) { throw 'Build failed' }
        $elf = "target/gray/$board-$mode.elf"
        Copy-Item -LiteralPath target/gray/thumbv8m.main-none-eabihf/release/lcd_gray_test -Destination $elf
        python scripts/check-ram-elf.py $elf
        if ($LASTEXITCODE) { throw 'Unexpected ELF layout' }
    }
}
```

`tools/ui-sim` で `cargo run --release -- lcd-gray --out out` を実行すると、
本体と同じ描画コードから A/B の PNG と3倍表示を生成できる。
色比較は [別の診断](rgb444-test.md) を使う。

## 実機での確認手順

以下は対象基板と USB シリアルが確認できた場合にだけ行う S18 の A の例。
通常動作を中断する。バックアップには設定等が含まれ得るので、Git 管理外の
`.local` で保管し、毎回新しいファイル名を使う。読み取りには pySerial が必要。

```powershell
New-Item -ItemType Directory -Force -Path .local/lcd-gray
scripts/load-lcd-gray.ps1 -Serial $serial -Elf target/gray/s18-A.elf -Backup .local/lcd-gray/before-s18-A.bin
python tools/read_lcd_gray.py --serial $serial --board s12+ --mode A --out .local/lcd-gray/s18-A.json
```

旧基板は `legacy-A.elf` と `--board legacy` を使う。B はファイル名と `--mode` を B にする。
応答の基板名はビルド時の配線を示す。モード、分周器設定、RAM 起動の応答、フレーム数の増加、
固定画素、DMA エラーと USB 切断の有無を調べる。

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
