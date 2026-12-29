//! What goes through the pipes: a head in JSON and, behind it, the content as it is.

use std::io::{self, ErrorKind, Read, Write};

use serde::{Deserialize, Serialize};

use crate::takes::roll_again::Rolls;

const MAGIC: [u8; 4] = *b"RRw1";
const MAX_HEAD: u32 = 1 << 20;
const MAX_BODY: u32 = 1 << 30;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is")]
pub enum Head {
    // From the windows to the recorder.
    /// The windows are there. `owner` = the main one as Windows knows it.
    Hello {
        owner: isize,
    },
    /// The page wants a command done.
    Call {
        id: u64,
        cmd: String,
        headers: Vec<(String, String)>,
        raw: bool,
    },
    /// The user wants to close the app.
    MayIClose,
    /// The content of the main window had died and is back.
    PageBack,

    // From the recorder to the windows.
    Answer {
        id: u64,
        ok: bool,
        raw: bool,
    },
    Event {
        name: String,
    },
    Front,
    /// A take rolls now, or no longer. The windows tell the next recorder after a crash.
    Rolls {
        who: Rolls,
    },
    /// Close as if the user had.
    Close,
    /// The recorder ends, and not by a crash.
    End,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub head: Head,
    pub body: Vec<u8>,
}

impl From<Head> for Frame {
    fn from(head: Head) -> Self {
        let body = Vec::new();
        Self { head, body }
    }
}

fn too_long(_: std::num::TryFromIntError) -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, "too long for the pipe")
}

pub fn write(to: &mut impl Write, frame: &Frame) -> io::Result<()> {
    let head = serde_json::to_vec(&frame.head)?;
    let mut start = Vec::with_capacity(12 + head.len());
    start.extend(MAGIC);
    start.extend(u32::try_from(head.len()).map_err(too_long)?.to_le_bytes());
    let body = u32::try_from(frame.body.len()).map_err(too_long)?;
    start.extend(body.to_le_bytes());
    start.extend(head);
    to.write_all(&start)?;
    to.write_all(&frame.body)?;
    to.flush()
}

/// `None` = the other side has closed the pipe.
pub fn read(from: &mut impl Read) -> io::Result<Option<Frame>> {
    let mut start = [0; 12];
    if from.read(&mut start[..1])? == 0 {
        return Ok(None);
    }
    from.read_exact(&mut start[1..])?;
    let [m0, m1, m2, m3, h0, h1, h2, h3, b0, b1, b2, b3] = start;
    let head = u32::from_le_bytes([h0, h1, h2, h3]);
    let body = u32::from_le_bytes([b0, b1, b2, b3]);
    if [m0, m1, m2, m3] != MAGIC || head > MAX_HEAD || body > MAX_BODY {
        return Err(io::Error::new(ErrorKind::InvalidData, "not a message"));
    }
    let head = serde_json::from_slice(&part(from, head)?)?;
    let body = part(from, body)?;
    Ok(Some(Frame { head, body }))
}

fn part(from: &mut impl Read, len: u32) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    from.take(u64::from(len)).read_to_end(&mut data)?;
    if data.len() == len as usize {
        Ok(data)
    } else {
        Err(ErrorKind::UnexpectedEof.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call() -> Frame {
        Frame {
            head: Head::Call {
                id: 7,
                cmd: "sides_load".into(),
                headers: vec![("x-name".into(), "a.pdf".into())],
                raw: true,
            },
            body: vec![0, 1, 2, 255],
        }
    }

    #[test]
    fn messages_come_out_as_they_went_in() {
        let mut pipe = Vec::new();
        let all = [
            call(),
            Head::MayIClose.into(),
            Head::Hello { owner: -3 }.into(),
        ];
        for f in &all {
            write(&mut pipe, f).expect("write");
        }
        let mut from = &pipe[..];
        for f in all {
            assert_eq!(read(&mut from).expect("read"), Some(f));
        }
        assert_eq!(read(&mut from).expect("end"), None);
    }

    #[test]
    fn a_cut_or_foreign_message_is_an_error_not_a_wait() {
        let mut pipe = Vec::new();
        write(&mut pipe, &call()).expect("write");
        for len in 1..pipe.len() {
            assert!(read(&mut &pipe[..len]).is_err(), "cut at {len}");
        }
        assert!(read(&mut &b"Gtk-Message: hello"[..]).is_err());
        let mut huge = MAGIC.to_vec();
        huge.extend([255; 8]);
        assert!(read(&mut &huge[..]).is_err());
    }
}
