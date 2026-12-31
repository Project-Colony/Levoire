//! The orders for the process that reads a PDF, its answers, and how they travel:
//! one line of JSON each, followed by the pixels of a page.

use super::{Entry, Link, Text};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

/// The longest answer without its pixels.
const LONGEST: usize = 64 << 20;
/// What ends the pixels.
pub const END: u8 = b'\n';

/// What is known of a file once it is open.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Facts {
    /// The width and the height of each page, in points.
    pub sizes: Vec<(f32, f32)>,
    /// What finds each page again in another version of the file: a checksum and
    /// a number of bytes.
    pub marks: Vec<(u32, u64)>,
    pub contents: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Order {
    /// The first one. Asked again when the password is not the right one.
    Open {
        password: String,
    },
    /// Some rows of a page drawn `width` by `height`.
    Draw {
        page: usize,
        width: u16,
        height: u32,
        rows: (u32, u32),
    },
    Links(usize),
    Words(usize),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Answer {
    Opened(Facts),
    Locked,
    /// It is not a PDF, or nothing can be read of it.
    Damaged,
    TooLarge,
    /// This page cannot be read. The others can.
    Failed,
    /// So many bytes of pixels come next, then [`END`].
    Drawn(usize),
    Links(Vec<Link>),
    Words(Text),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Reply {
    pub answer: Answer,
    /// The memory that the process has now, in bytes.
    pub memory: u64,
}

/// Why the other process has to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    /// It ended by itself, or the system ended it.
    Died,
    /// No answer in time.
    Hung,
    /// Something else than what was asked.
    Nonsense,
}

/// Levoire's end of the line.
pub struct Line {
    stream: UnixStream,
    /// Bytes that came with the end of the last answer.
    ahead: Vec<u8>,
}

impl Line {
    pub fn new(stream: UnixStream) -> Self {
        Self {
            stream,
            ahead: Vec::new(),
        }
    }

    /// Sends an order and waits for its answer. `pixels` is how many bytes it can
    /// have, to the byte.
    pub fn ask(
        &mut self,
        order: &Order,
        pixels: usize,
        limit: Duration,
    ) -> Result<(Reply, Vec<u8>), Broken> {
        let end = Instant::now() + limit;
        let mut order = serde_json::to_vec(order).map_err(|_| Broken::Nonsense)?;
        order.push(b'\n');
        self.stream
            .set_write_timeout(Some(limit))
            .map_err(broken_by)?;
        self.stream.write_all(&order).map_err(broken_by)?;

        let words = self.words(end)?;
        let reply: Reply = serde_json::from_slice(&words).map_err(|_| Broken::Nonsense)?;
        let mut drawn = Vec::new();
        if let Answer::Drawn(length) = reply.answer {
            // Before any memory is taken for them.
            if length != pixels {
                return Err(Broken::Nonsense);
            }
            drawn = self.bytes(length, end)?;
            if self.bytes(1, end)? != [END] {
                return Err(Broken::Nonsense);
            }
        }
        // It only speaks when it is asked.
        if self.ahead.is_empty() {
            Ok((reply, drawn))
        } else {
            Err(Broken::Nonsense)
        }
    }

    /// Waits for some bytes, until `end`.
    fn read(&mut self, into: &mut [u8], end: Instant) -> Result<usize, Broken> {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Broken::Hung);
        }
        self.stream
            .set_read_timeout(Some(left))
            .map_err(broken_by)?;
        match self.stream.read(into) {
            Ok(0) => Err(Broken::Died),
            Ok(count) => Ok(count),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(0),
            Err(error) => Err(broken_by(error)),
        }
    }

    /// The bytes up to the end of the line.
    fn words(&mut self, end: Instant) -> Result<Vec<u8>, Broken> {
        let mut words = std::mem::take(&mut self.ahead);
        let mut searched = 0;
        loop {
            if let Some(length) = words[searched..].iter().position(|byte| *byte == b'\n') {
                self.ahead = words.split_off(searched + length + 1);
                return Ok(words);
            }
            searched = words.len();
            if searched > LONGEST {
                return Err(Broken::Nonsense);
            }
            let mut some = [0; 16 << 10];
            let count = self.read(&mut some, end)?;
            words.extend_from_slice(&some[..count]);
        }
    }

    fn bytes(&mut self, length: usize, end: Instant) -> Result<Vec<u8>, Broken> {
        let known = self.ahead.len().min(length);
        let mut bytes = vec![0; length];
        bytes[..known].copy_from_slice(&self.ahead[..known]);
        self.ahead.drain(..known);
        let mut filled = known;
        while filled < length {
            filled += self.read(&mut bytes[filled..], end)?;
        }
        Ok(bytes)
    }
}

fn broken_by(error: io::Error) -> Broken {
    match error.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => Broken::Hung,
        _ => Broken::Died,
    }
}
