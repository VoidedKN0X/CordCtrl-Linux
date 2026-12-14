// SPDX-License-Identifier: GPL-3.0-only
//! The Gateway's zlib-stream transport compression: one inflate context for the whole connection;
//! a message is complete when a frame ends with the Z_SYNC_FLUSH marker 00 00 FF FF.

use flate2::{Decompress, FlushDecompress};

const SUFFIX: [u8; 4] = [0x00, 0x00, 0xFF, 0xFF];

pub struct Inflater {
    d: Decompress,
    buf: Vec<u8>,
}

impl Default for Inflater {
    fn default() -> Self {
        Self::new()
    }
}

impl Inflater {
    pub fn new() -> Self {
        Self { d: Decompress::new(true), buf: Vec::new() }
    }

    /// Adds a binary frame; returns the message once one is complete.
    pub fn push(&mut self, data: &[u8]) -> Option<anyhow::Result<String>> {
        self.buf.extend_from_slice(data);
        if self.buf.len() < 4 || self.buf[self.buf.len() - 4..] != SUFFIX {
            return None;
        }
        let input = std::mem::take(&mut self.buf);
        Some(self.inflate(&input))
    }

    fn inflate(&mut self, mut input: &[u8]) -> anyhow::Result<String> {
        let mut out: Vec<u8> = Vec::with_capacity(input.len() * 4 + 1024);
        loop {
            if out.capacity() - out.len() < 4096 {
                out.reserve(64 * 1024);
            }
            let (before_in, before_out) = (self.d.total_in(), self.d.total_out());
            self.d.decompress_vec(input, &mut out, FlushDecompress::Sync)?;
            let used = (self.d.total_in() - before_in) as usize;
            let made = self.d.total_out() - before_out;
            input = &input[used..];
            if used == 0 && made == 0 {
                // Nothing more comes out: done when everything was read.
                if input.is_empty() {
                    break;
                }
                anyhow::bail!("zlib stream stalled");
            }
        }
        Ok(String::from_utf8(out)?)
    }
}

/// The other side (for the mock Gateway and tests): deflates messages into one zlib stream.
pub struct Deflater {
    c: flate2::Compress,
}

impl Default for Deflater {
    fn default() -> Self {
        Self::new()
    }
}

impl Deflater {
    pub fn new() -> Self {
        Self { c: flate2::Compress::new(flate2::Compression::fast(), true) }
    }
    pub fn compress(&mut self, text: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(text.len() + 64);
        let mut input = text.as_bytes();
        loop {
            if out.capacity() - out.len() < 1024 {
                out.reserve(16 * 1024);
            }
            let before = self.c.total_in();
            let _ = self.c.compress_vec(input, &mut out, flate2::FlushCompress::Sync);
            input = &input[(self.c.total_in() - before) as usize..];
            if input.is_empty() && out.len() < out.capacity() && out.ends_with(&SUFFIX) {
                break;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_round_trip_split_frames() {
        let mut def = Deflater::new();
        let mut inf = Inflater::new();
        let big = "x".repeat(300_000);
        for msg in ["{\"op\":10}", &big, "{\"t\":\"READY\"}"] {
            let data = def.compress(msg);
            // Split into pieces like a WebSocket might.
            let (a, b) = data.split_at(data.len() / 2);
            assert!(inf.push(a).is_none() || a.ends_with(&SUFFIX));
            let got = inf.push(b).expect("complete").unwrap();
            assert_eq!(got, msg);
        }
    }
}
