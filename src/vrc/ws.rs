//! WebSocket (RFC 6455) のクライアント側の最小限 (純粋、ホストでテストする)
//!
//! VRChat の pipeline (`wss://pipeline.vrchat.cloud/?authToken=…`) を受けるためだけのもの:
//! - [`handshake_request`] で Upgrade の要求を組み立てる
//! - [`handshake_response`] で `101` を確かめ、見出しの長さを返す
//! - [`encode_frame`] でクライアントからのフレームを作る (必ずマスクする)
//! - [`Decoder`] でサーバーからのフレームを少しずつ受け、メッセージ単位で返す (断片化にも対応)

use core::fmt::Write as _;

use heapless::String;

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `Sec-WebSocket-Key` (乱数 16 バイトの base64、24 文字)
pub fn key_base64(random: &[u8; 16]) -> String<24> {
    let mut out = String::new();
    for chunk in random.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            let c = if i <= chunk.len() { B64[((n >> (18 - 6 * i)) & 63) as usize] as char } else { '=' };
            let _ = out.push(c);
        }
    }
    out
}

/// Upgrade の要求 (`path` は `/?authToken=…`)
pub fn handshake_request<const N: usize>(out: &mut String<N>, host: &str, path: &str, key: &str, user_agent: &str) -> core::fmt::Result {
    out.clear();
    write!(
        out,
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nUser-Agent: {user_agent}\r\n\r\n"
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandshakeError {
    /// 見出しがまだ終わっていない (もっと読む)
    Incomplete,
    /// 101 以外 (401 ならログインが切れている)
    Status(u16),
    /// 読めない
    Malformed,
}

/// 応答の見出しを確かめる。成功なら見出しの長さ (この後ろはフレーム)。
/// `Sec-WebSocket-Accept` は確かめない (TLS の中なので、なりすましの心配は TLS 側にある)
pub fn handshake_response(head: &[u8]) -> Result<usize, HandshakeError> {
    let Some(end) = head.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Err(HandshakeError::Incomplete);
    };
    let text = core::str::from_utf8(&head[..end]).map_err(|_| HandshakeError::Malformed)?;
    let status_line = text.lines().next().ok_or(HandshakeError::Malformed)?;
    let mut parts = status_line.split(' ');
    if !parts.next().is_some_and(|v| v.starts_with("HTTP/1.")) {
        return Err(HandshakeError::Malformed);
    }
    let code: u16 = parts.next().and_then(|c| c.parse().ok()).ok_or(HandshakeError::Malformed)?;
    if code != 101 {
        return Err(HandshakeError::Status(code));
    }
    let upgraded = text
        .lines()
        .skip(1)
        .filter_map(|l| l.split_once(':'))
        .any(|(k, v)| k.trim().eq_ignore_ascii_case("upgrade") && v.trim().eq_ignore_ascii_case("websocket"));
    if !upgraded {
        return Err(HandshakeError::Malformed);
    }
    Ok(end + 4)
}

/// 応答の見出しの `Retry-After` (秒)。無い / 読めなければ None
pub fn retry_after(head: &[u8]) -> Option<u32> {
    let end = head.windows(4).position(|w| w == b"\r\n\r\n")?;
    let text = core::str::from_utf8(&head[..end]).ok()?;
    text.lines()
        .skip(1)
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("retry-after"))
        .and_then(|(_, v)| v.trim().parse().ok())
}

pub const OP_CONTINUATION: u8 = 0x0;
pub const OP_TEXT: u8 = 0x1;
pub const OP_BINARY: u8 = 0x2;
pub const OP_CLOSE: u8 = 0x8;
pub const OP_PING: u8 = 0x9;
pub const OP_PONG: u8 = 0xA;

/// クライアントのフレーム (FIN、マスク付き)。`out` は `payload.len() + 14` 以上。書いた長さを返す
pub fn encode_frame(opcode: u8, payload: &[u8], mask: [u8; 4], out: &mut [u8]) -> usize {
    let len = payload.len();
    out[0] = 0x80 | (opcode & 0x0f);
    let mut i = 2;
    if len < 126 {
        out[1] = 0x80 | len as u8;
    } else if len <= 0xffff {
        out[1] = 0x80 | 126;
        out[2..4].copy_from_slice(&(len as u16).to_be_bytes());
        i = 4;
    } else {
        out[1] = 0x80 | 127;
        out[2..10].copy_from_slice(&(len as u64).to_be_bytes());
        i = 10;
    }
    out[i..i + 4].copy_from_slice(&mask);
    i += 4;
    for (k, b) in payload.iter().enumerate() {
        out[i + k] = b ^ mask[k % 4];
    }
    i + len
}

/// プロトコル違反 (つなぎ直す)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProtocolError;

/// [`Decoder`] が返すもの
#[derive(Debug, PartialEq, Eq)]
pub enum Frame<'a> {
    /// テキスト / バイナリのメッセージ (断片はつないで 1 つにしてある)
    /// `payload` は書き換えてよい (pipeline がその場でエスケープを戻す)
    Message { text: bool, payload: &'a mut [u8] },
    /// 入れ物に収まらなかったメッセージ (中身は捨てた)
    TooBig { len: usize },
    Ping(&'a [u8]),
    Pong,
    /// 閉じる (理由のコード。無ければ 1005)
    Close(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Head,
    Payload,
}

/// サーバーからのフレームを少しずつ読む。`N` はメッセージの入れ物の大きさ
pub struct Decoder<const N: usize> {
    head: [u8; 14],
    head_len: usize,
    state: State,
    opcode: u8,
    fin: bool,
    mask: Option<[u8; 4]>,
    remaining: u64,
    read: u64,
    /// 組み立て中のメッセージ (データ)
    msg: [u8; N],
    msg_len: usize,
    msg_text: bool,
    msg_overflow: usize,
    in_message: bool,
    /// 制御フレーム (≤ 125 B)
    ctrl: [u8; 125],
    ctrl_len: usize,
}

impl<const N: usize> Default for Decoder<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Decoder<N> {
    pub const fn new() -> Self {
        Self {
            head: [0; 14],
            head_len: 0,
            state: State::Head,
            opcode: 0,
            fin: false,
            mask: None,
            remaining: 0,
            read: 0,
            msg: [0; N],
            msg_len: 0,
            msg_text: false,
            msg_overflow: 0,
            in_message: false,
            ctrl: [0; 125],
            ctrl_len: 0,
        }
    }

    pub fn reset(&mut self) {
        self.head_len = 0;
        self.state = State::Head;
        self.msg_len = 0;
        self.msg_overflow = 0;
        self.in_message = false;
        self.ctrl_len = 0;
    }

    /// 受けたバイト列を与える。メッセージや制御フレームがそろうたびに `on` を呼ぶ。
    /// プロトコル違反なら Err (つなぎ直す)
    pub fn feed(&mut self, mut data: &[u8], mut on: impl FnMut(Frame<'_>)) -> Result<(), ProtocolError> {
        while !data.is_empty() {
            match self.state {
                State::Head => {
                    // 必要な見出しの長さが分かるまで 1 バイトずつためる
                    let need = self.head_need();
                    let take = (need - self.head_len).min(data.len());
                    self.head[self.head_len..self.head_len + take].copy_from_slice(&data[..take]);
                    self.head_len += take;
                    data = &data[take..];
                    if self.head_len == self.head_need() {
                        self.start_frame()?;
                        if self.remaining == 0 {
                            self.end_frame(&mut on);
                        }
                    }
                }
                State::Payload => {
                    let take = (self.remaining.min(data.len() as u64)) as usize;
                    self.payload(&data[..take]);
                    data = &data[take..];
                    self.remaining -= take as u64;
                    if self.remaining == 0 {
                        self.end_frame(&mut on);
                    }
                }
            }
        }
        Ok(())
    }

    /// 今ためている見出しで、見出しの全体の長さ
    fn head_need(&self) -> usize {
        if self.head_len < 2 {
            return 2;
        }
        let mut n = match self.head[1] & 0x7f {
            126 => 4,
            127 => 10,
            _ => 2,
        };
        if self.head[1] & 0x80 != 0 {
            n += 4;
        }
        n
    }

    fn start_frame(&mut self) -> Result<(), ProtocolError> {
        let b0 = self.head[0];
        let b1 = self.head[1];
        self.fin = b0 & 0x80 != 0;
        self.opcode = b0 & 0x0f;
        let (len, mut i) = match b1 & 0x7f {
            126 => (u64::from(u16::from_be_bytes([self.head[2], self.head[3]])), 4),
            127 => (u64::from_be_bytes(self.head[2..10].try_into().map_err(|_| ProtocolError)?), 10),
            n => (u64::from(n), 2),
        };
        self.mask = if b1 & 0x80 != 0 {
            let m = [self.head[i], self.head[i + 1], self.head[i + 2], self.head[i + 3]];
            i += 4;
            Some(m)
        } else {
            None
        };
        let _ = i;
        let control = self.opcode & 0x08 != 0;
        if control && (len > 125 || !self.fin) {
            return Err(ProtocolError);
        }
        match self.opcode {
            OP_TEXT | OP_BINARY => {
                if self.in_message {
                    return Err(ProtocolError);
                }
                self.in_message = true;
                self.msg_text = self.opcode == OP_TEXT;
                self.msg_len = 0;
                self.msg_overflow = 0;
            }
            OP_CONTINUATION if !self.in_message => return Err(ProtocolError),
            OP_CONTINUATION | OP_CLOSE | OP_PING | OP_PONG => {}
            _ => return Err(ProtocolError),
        }
        self.ctrl_len = 0;
        self.remaining = len;
        self.read = 0;
        self.head_len = 0;
        self.state = State::Payload;
        Ok(())
    }

    fn payload(&mut self, chunk: &[u8]) {
        let control = self.opcode & 0x08 != 0;
        for &b in chunk {
            let b = match self.mask {
                Some(m) => b ^ m[(self.read % 4) as usize],
                None => b,
            };
            self.read += 1;
            if control {
                self.ctrl[self.ctrl_len] = b;
                self.ctrl_len += 1;
            } else if self.msg_len < N && self.msg_overflow == 0 {
                self.msg[self.msg_len] = b;
                self.msg_len += 1;
            } else {
                self.msg_overflow += 1;
            }
        }
    }

    fn end_frame(&mut self, on: &mut impl FnMut(Frame<'_>)) {
        self.state = State::Head;
        self.head_len = 0;
        match self.opcode {
            OP_PING => on(Frame::Ping(&self.ctrl[..self.ctrl_len])),
            OP_PONG => on(Frame::Pong),
            OP_CLOSE => {
                let code = if self.ctrl_len >= 2 { u16::from_be_bytes([self.ctrl[0], self.ctrl[1]]) } else { 1005 };
                on(Frame::Close(code));
            }
            _ => {
                if self.fin {
                    self.in_message = false;
                    if self.msg_overflow > 0 {
                        on(Frame::TooBig { len: self.msg_len + self.msg_overflow });
                    } else {
                        on(Frame::Message { text: self.msg_text, payload: &mut self.msg[..self.msg_len] });
                    }
                    self.msg_len = 0;
                    self.msg_overflow = 0;
                }
            }
        }
    }
}
