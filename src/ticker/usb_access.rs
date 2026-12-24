//! Bounded framing for the read-only USB `WEB_ACCESS` query.

/// A USB request must never expose a code hidden by the owner or a stale URL.
pub fn can_disclose(show: bool, listening: bool, online: bool, url: &str, code: &str) -> bool {
    show && listening && online && !url.is_empty()
        && code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit())
}

const REQUEST: &[u8] = b"WEB_ACCESS";

#[derive(Default)]
pub struct AccessRequest {
    line: [u8; 11],
    len: usize,
    overflow: bool,
}

impl AccessRequest {
    /// Count complete queries, including lines split across USB packets.
    /// Oversized or unknown commands are ignored through the next newline.
    pub fn receive(&mut self, data: &[u8]) -> usize {
        let mut requests = 0;
        for &byte in data {
            if byte == b'\n' {
                let line = &self.line[..self.len];
                if !self.overflow && (line == REQUEST || line.strip_suffix(b"\r") == Some(REQUEST))
                {
                    requests += 1;
                }
                self.len = 0;
                self.overflow = false;
            } else if !self.overflow {
                if self.len < self.line.len() {
                    self.line[self.len] = byte;
                    self.len += 1;
                } else {
                    self.overflow = true;
                }
            }
        }
        requests
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_fragmented_lf_and_crlf_queries() {
        let mut request = AccessRequest::default();
        assert_eq!(request.receive(b"WEB_"), 0);
        assert_eq!(request.receive(b"ACCESS\r"), 0);
        assert_eq!(request.receive(b"\nWEB_ACCESS\n"), 2);
    }

    #[test]
    fn never_answers_incomplete_or_unknown_commands() {
        let mut request = AccessRequest::default();
        for data in [
            b"wifi_password\n".as_slice(),
            b" WEB_ACCESS\n",
            b"WEB\r_ACCESS\n",
            b"WEB_ACCESS\0\n",
        ] {
            assert_eq!(request.receive(data), 0);
        }
        assert_eq!(request.receive(b"WEB_ACCESS"), 0);
        assert_eq!(request.receive(b"\n"), 1);
    }

    #[test]
    fn overflow_discards_suffix_until_newline_then_recovers() {
        let mut request = AccessRequest::default();
        assert_eq!(request.receive(&[b'x'; 4096]), 0);
        assert_eq!(request.receive(b"WEB_ACCESS\n"), 0);
        assert_eq!(request.receive(b"WEB_ACCESS\n"), 1);
    }
}
