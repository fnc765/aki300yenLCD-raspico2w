# Noto Sans CJK JP (vrc_friends の画面の字)

`vrc_friends` の画面の字は、Noto Sans CJK JP をアンチエイリアスつきでラスタライズした表を使う
(東雲 14 ドットの代わり。`ticker` は今も東雲)。フォントファイルそのものは含めない。

- 取得元: Debian / Ubuntu の `fonts-noto-cjk` 1:20230817+repack1-3
  (`/usr/share/fonts/opentype/noto/NotoSansCJK-{Regular,Bold}.ttc`、TTC の 0 番が JP)
- 生成: `python3 tools/ui-sim/gen_notofont.py <Regular.ttc> <Bold.ttc>` (Pillow)
- ライセンス: SIL Open Font License 1.1。原文は [LICENSE](LICENSE)。

| ファイル | 中身 | 大きさ |
|---|---|---|
| `body.bin` | Regular 14 px、2 bit (4 段階)。東雲と同じ JIS X 0208 + 0201 に Latin-1 と ♡ ☆ などの記号、7,144 字 | 408,193 B |
| `big.bin` | Bold 24 px、4 bit。ASCII、かな、Latin-1、記号の 411 字 (漢字は `body` を拡大して描く) | 70,717 B |
| `small.bin` | Regular 11 px、4 bit。ASCII の 95 字 (時間や人数の小さな数字) | 3,042 B |

`body` を 2 bit にしたのは大きさのため (4 bit だと 735 KB)。14 px では 16 段階と見分けがつかなかった。
読み手は `src/font/noto.rs` (二分探索、`(x, y, アルファ)` を閉包に渡す)。色を混ぜるのは
`src/vrc/screen.rs` の `Frame::mix`。
