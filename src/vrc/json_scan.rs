//! 少ないメモリで JSON を流しながら読む (VRChat API の応答用、純粋、ホストでテストする)
//!
//! VRChat の応答は大きい (`/auth/user` は 10 kB 超、フレンド一覧は 1 人 0.5〜1.5 kB) ので、本文を全部
//! バッファに置かずに TLS から読んだ断片を [`Scanner::feed`] に順に渡し、欲しい値だけをイベントで拾う。
//!
//! - キーは [`KEY_MAX`] バイト、文字列の値は [`VALUE_MAX`] バイトまで保持し、超えた分は捨てて `truncated`。
//! - 文字列のエスケープ (`\n` `\"` `\uXXXX` とサロゲートペア) は UTF-8 に戻す。
//! - `depth` は値を含んでいる入れ物の深さ (最上位の `{` の中の値は 1)。配列の要素の `key` は空文字。
//! - 構文の誤りは厳密に検査しない (壊れた入力でも panic せず、変な値を返すだけ)。

use heapless::{String, Vec};

/// キーの最大バイト数 (VRChat のキーは短い)
pub const KEY_MAX: usize = 32;
/// 文字列の値の最大バイト数 (表示名、ID、URL)
pub const VALUE_MAX: usize = 192;
/// 入れ物の入れ子の上限 (超えた分は深さだけ数える)
pub const MAX_DEPTH: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Object,
    Array,
}

/// [`Scanner::feed`] が渡すイベント
#[derive(Debug, PartialEq, Eq)]
pub enum Event<'a> {
    /// 入れ物の始まり。`depth` は新しい入れ物の深さ (最上位の入れ物は 1)、`key` は親の中でのキー
    Start { kind: Kind, depth: u8, key: &'a str },
    /// 入れ物の終わり (`depth` は終わった入れ物の深さ)
    End { kind: Kind, depth: u8 },
    /// 文字列の値
    Str { depth: u8, key: &'a str, value: &'a str, truncated: bool },
    /// 数値 / true / false / null (書かれたまま)
    Lit { depth: u8, key: &'a str, value: &'a str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Normal,
    Str,
    Escape,
    Unicode { left: u8, acc: u16 },
    Lit,
}

pub struct Scanner {
    stack: [Kind; MAX_DEPTH],
    depth: usize,
    mode: Mode,
    /// 今の文字列がオブジェクトのキーか
    str_is_key: bool,
    /// オブジェクトの中で次に来る文字列がキーか
    expect_key: bool,
    key: String<KEY_MAX>,
    buf: Vec<u8, VALUE_MAX>,
    truncated: bool,
    high_surrogate: Option<u16>,
}

impl Default for Scanner {
    fn default() -> Self {
        Self::new()
    }
}

impl Scanner {
    pub const fn new() -> Self {
        Self {
            stack: [Kind::Object; MAX_DEPTH],
            depth: 0,
            mode: Mode::Normal,
            str_is_key: false,
            expect_key: false,
            key: String::new(),
            buf: Vec::new(),
            truncated: false,
            high_surrogate: None,
        }
    }

    /// 最初の状態に戻す (次の応答を読む前に)
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// 今の深さ (最上位の入れ物の中なら 1)
    pub fn depth(&self) -> usize {
        self.depth
    }

    fn top(&self) -> Option<Kind> {
        if self.depth == 0 {
            None
        } else {
            Some(self.stack[(self.depth - 1).min(MAX_DEPTH - 1)])
        }
    }

    /// 値を読み終えた後: オブジェクトの中なら次はキー
    fn value_done(&mut self) {
        self.key.clear();
        self.expect_key = false;
    }

    fn push_byte(&mut self, b: u8) {
        if self.buf.push(b).is_err() {
            self.truncated = true;
        }
    }

    fn push_char(&mut self, ch: char) {
        let mut tmp = [0u8; 4];
        let encoded = ch.encode_utf8(&mut tmp);
        if self.buf.len() + encoded.len() > VALUE_MAX {
            self.truncated = true;
            return;
        }
        for &b in encoded.as_bytes() {
            let _ = self.buf.push(b);
        }
    }

    fn push_unit(&mut self, unit: u16) {
        match unit {
            0xD800..=0xDBFF => {
                if self.high_surrogate.is_some() {
                    self.push_char(char::REPLACEMENT_CHARACTER);
                }
                self.high_surrogate = Some(unit);
            }
            0xDC00..=0xDFFF => match self.high_surrogate.take() {
                Some(high) => {
                    let code = 0x10000 + ((u32::from(high) - 0xD800) << 10) + (u32::from(unit) - 0xDC00);
                    self.push_char(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
                }
                None => self.push_char(char::REPLACEMENT_CHARACTER),
            },
            _ => {
                if self.high_surrogate.take().is_some() {
                    self.push_char(char::REPLACEMENT_CHARACTER);
                }
                self.push_char(char::from_u32(u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER));
            }
        }
    }

    fn flush_surrogate(&mut self) {
        if self.high_surrogate.take().is_some() {
            self.push_char(char::REPLACEMENT_CHARACTER);
        }
    }

    /// `buf` を UTF-8 として読める所まで (切り詰めで文字の途中になった分を落とす)
    fn buf_str(buf: &[u8]) -> &str {
        match core::str::from_utf8(buf) {
            Ok(s) => s,
            Err(e) => core::str::from_utf8(&buf[..e.valid_up_to()]).unwrap_or(""),
        }
    }

    fn finish_string(&mut self, f: &mut impl FnMut(Event<'_>)) {
        self.flush_surrogate();
        if self.str_is_key {
            self.key.clear();
            let text = Self::buf_str(&self.buf);
            let mut end = text.len().min(KEY_MAX);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            let _ = self.key.push_str(&text[..end]);
            self.expect_key = false;
        } else {
            let depth = self.depth.min(u8::MAX as usize) as u8;
            f(Event::Str { depth, key: self.key.as_str(), value: Self::buf_str(&self.buf), truncated: self.truncated });
            self.value_done();
        }
        self.buf.clear();
        self.truncated = false;
        self.mode = Mode::Normal;
    }

    fn finish_lit(&mut self, f: &mut impl FnMut(Event<'_>)) {
        let depth = self.depth.min(u8::MAX as usize) as u8;
        f(Event::Lit { depth, key: self.key.as_str(), value: Self::buf_str(&self.buf) });
        self.value_done();
        self.buf.clear();
        self.truncated = false;
        self.mode = Mode::Normal;
    }

    fn normal(&mut self, b: u8, f: &mut impl FnMut(Event<'_>)) {
        match b {
            b'{' | b'[' => {
                let kind = if b == b'{' { Kind::Object } else { Kind::Array };
                if self.depth < MAX_DEPTH {
                    self.stack[self.depth] = kind;
                }
                self.depth += 1;
                let depth = self.depth.min(u8::MAX as usize) as u8;
                f(Event::Start { kind, depth, key: self.key.as_str() });
                self.key.clear();
                self.expect_key = kind == Kind::Object;
            }
            b'}' | b']' => {
                let kind = if b == b'}' { Kind::Object } else { Kind::Array };
                let depth = self.depth.min(u8::MAX as usize) as u8;
                f(Event::End { kind, depth });
                self.depth = self.depth.saturating_sub(1);
                self.value_done();
            }
            b',' => {
                self.expect_key = self.top() == Some(Kind::Object);
                self.key.clear();
            }
            b':' => self.expect_key = false,
            b'"' => {
                self.str_is_key = self.top() == Some(Kind::Object) && self.expect_key;
                self.buf.clear();
                self.truncated = false;
                self.mode = Mode::Str;
            }
            b' ' | b'\t' | b'\r' | b'\n' => {}
            _ => {
                self.buf.clear();
                self.truncated = false;
                self.push_byte(b);
                self.mode = Mode::Lit;
            }
        }
    }

    /// 本文の断片を順に渡す。区切りはどこでもよい (文字やエスケープの途中でも)
    pub fn feed(&mut self, data: &[u8], mut f: impl FnMut(Event<'_>)) {
        for &b in data {
            match self.mode {
                Mode::Normal => self.normal(b, &mut f),
                Mode::Str => match b {
                    b'"' => self.finish_string(&mut f),
                    b'\\' => self.mode = Mode::Escape,
                    _ => {
                        self.flush_surrogate();
                        self.push_byte(b);
                    }
                },
                Mode::Escape => {
                    self.mode = Mode::Str;
                    let unit = match b {
                        b'n' => Some(b'\n'),
                        b't' => Some(b'\t'),
                        b'r' => Some(b'\r'),
                        b'b' => Some(0x08),
                        b'f' => Some(0x0c),
                        b'u' => {
                            self.mode = Mode::Unicode { left: 4, acc: 0 };
                            None
                        }
                        other => Some(other), // \" \\ \/ と未知のもの
                    };
                    if let Some(c) = unit {
                        self.flush_surrogate();
                        self.push_byte(c);
                    }
                }
                Mode::Unicode { left, acc } => {
                    let digit = (b as char).to_digit(16).unwrap_or(0) as u16;
                    let acc = (acc << 4) | digit;
                    if left == 1 {
                        self.mode = Mode::Str;
                        self.push_unit(acc);
                    } else {
                        self.mode = Mode::Unicode { left: left - 1, acc };
                    }
                }
                Mode::Lit => match b {
                    b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n' => {
                        self.finish_lit(&mut f);
                        self.normal(b, &mut f);
                    }
                    _ => self.push_byte(b),
                },
            }
        }
    }

    /// 本文の終わり。最上位がむき出しの数値などで終わったときだけ意味がある
    pub fn finish(&mut self, mut f: impl FnMut(Event<'_>)) {
        if self.mode == Mode::Lit {
            self.finish_lit(&mut f);
        }
    }
}
