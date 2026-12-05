// SPDX-License-Identifier: GPL-3.0-or-later
//! Splitting a byte stream into lines.

use std::io::{self, BufRead, BufReader, ErrorKind, Read};

/// Reads newline-terminated UTF-8 lines, skipping empty ones.
///
/// A line longer than [`Self::MAX_LINE`] is an error, so a misbehaving peer
/// can't make the reader buffer without limit.
pub struct LineReader<R> {
    inner: BufReader<R>,
    buf: Vec<u8>,
}

impl<R: Read> LineReader<R> {
    pub const MAX_LINE: usize = 1 << 20;

    pub fn new(reader: R) -> Self {
        Self {
            inner: BufReader::new(reader),
            buf: Vec::new(),
        }
    }

    /// The next non-empty line without its terminator, or `None` at the end of the stream.
    pub fn next_line(&mut self) -> io::Result<Option<String>> {
        loop {
            self.buf.clear();
            let limit = Self::MAX_LINE as u64 + 1;
            let n = (&mut self.inner)
                .take(limit)
                .read_until(b'\n', &mut self.buf)?;
            if n == 0 {
                return Ok(None);
            }
            if self.buf.last() == Some(&b'\n') {
                self.buf.pop();
            } else if self.buf.len() > Self::MAX_LINE {
                return Err(io::Error::new(ErrorKind::InvalidData, "line too long"));
            }
            if self.buf.last() == Some(&b'\r') {
                self.buf.pop();
            }
            if self.buf.is_empty() {
                continue;
            }
            let line = String::from_utf8(std::mem::take(&mut self.buf))
                .map_err(|_| io::Error::new(ErrorKind::InvalidData, "line is not UTF-8"))?;
            return Ok(Some(line));
        }
    }
}
