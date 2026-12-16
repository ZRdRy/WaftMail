//! Decoding in a process of its own. rav1d 1.1.0 can panic on damaged AV1 data (an `unwrap` in
//! its error path, `decode.rs:4997`, found by this crate's damaged-file test), and its entry
//! points are `extern "C"`, so the panic aborts the whole process. A mail's attachment is
//! anyone's file: the app decodes it in a child (the app's own executable, started with an
//! argument that makes it serve one picture, [`serve`]), which can fail or be killed without
//! taking the app with it.
//!
//! The child reads the file on its stdin and writes `OK`, the width and height (u32, little
//! endian) and the RGBA bytes, or `ER` and the error, on its stdout.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::{decode, Error, Picture, MAX_PIXELS};

/// The longest a file the child reads may be (the app previews attachments of at most 512 KB).
pub const MAX_FILE: usize = 64 << 20;

/// How long the child may take before it is stopped.
pub const TIME_LIMIT: Duration = Duration::from_secs(15);

/// Decodes `bytes` in a child process: `program` started with `args`, which must call
/// [`serve`] (the app: its own executable and [`CHILD_ARG`]). A child that dies, is too slow
/// or answers nonsense is [`Error::Child`].
pub fn decode_in_child(bytes: &[u8], program: &Path, args: &[&str]) -> Result<Picture, Error> {
    if bytes.len() > MAX_FILE {
        return Err(Error::Container("the file is too large".into()));
    }
    let failed = |what: &str| Error::Child(what.to_owned());
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: never a console window for it.
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|e| failed(&format!("not started: {e}")))?;
    let mut stdin = child.stdin.take().ok_or_else(|| failed("no stdin"))?;
    let mut stdout = child.stdout.take().ok_or_else(|| failed("no stdout"))?;
    let input = bytes.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let reader = std::thread::spawn(move || {
        let mut answer = Vec::new();
        let limit = 10 + MAX_PIXELS as u64 * 4;
        let _ = stdout.by_ref().take(limit).read_to_end(&mut answer);
        answer
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < TIME_LIMIT => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(failed("too slow, stopped"));
            }
        }
    };
    let _ = writer.join();
    let answer = reader.join().map_err(|_| failed("unreadable answer"))?;
    if !status.success() {
        return Err(failed(&format!("ended with {status}")));
    }
    read_answer(&answer).ok_or_else(|| failed("an answer that isn't a picture"))?
}

/// The argument the app starts its child with.
pub const CHILD_ARG: &str = "--waft-decode-avif";

/// The child's side: reads a file on stdin, decodes it and answers on stdout. Returns the exit
/// code. A panic in the decoder ends the process here, which the parent sees.
pub fn serve() -> i32 {
    let mut bytes = Vec::new();
    if std::io::stdin().lock().take(MAX_FILE as u64 + 1).read_to_end(&mut bytes).is_err() || bytes.len() > MAX_FILE {
        return 2;
    }
    let answer = answer(decode(&bytes));
    let mut out = std::io::stdout().lock();
    if out.write_all(&answer).and_then(|()| out.flush()).is_err() {
        return 3;
    }
    0
}

fn answer(result: Result<Picture, Error>) -> Vec<u8> {
    match result {
        Ok(p) => {
            let mut out = Vec::with_capacity(10 + p.rgba.len());
            out.extend_from_slice(b"OK");
            out.extend_from_slice(&p.width.to_le_bytes());
            out.extend_from_slice(&p.height.to_le_bytes());
            out.extend_from_slice(&p.rgba);
            out
        }
        Err(e) => [b"ER".as_slice(), e.to_string().as_bytes()].concat(),
    }
}

fn read_answer(answer: &[u8]) -> Option<Result<Picture, Error>> {
    match answer.get(..2)? {
        b"OK" => {
            let width = u32::from_le_bytes(answer.get(2..6)?.try_into().ok()?);
            let height = u32::from_le_bytes(answer.get(6..10)?.try_into().ok()?);
            let rgba = answer.get(10..)?;
            (width as u64 * height as u64 <= MAX_PIXELS as u64 && rgba.len() as u64 == width as u64 * height as u64 * 4)
                .then(|| Ok(Picture { width, height, rgba: rgba.to_vec() }))
        }
        b"ER" => Some(Err(Error::Child(String::from_utf8_lossy(&answer[2..]).into_owned()))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_back_as_written() {
        let picture = Picture { width: 2, height: 1, rgba: vec![1, 2, 3, 4, 5, 6, 7, 8] };
        assert_eq!(read_answer(&answer(Ok(picture.clone()))), Some(Ok(picture)));
        assert_eq!(read_answer(&answer(Err(Error::Decode(-22)))), Some(Err(Error::Child("AV1 decoder error -22".into()))));
        // Short, long or unknown answers are nothing.
        let mut short = answer(Ok(Picture { width: 2, height: 1, rgba: vec![0; 8] }));
        short.pop();
        assert_eq!(read_answer(&short), None);
        assert_eq!(read_answer(b"OK\x01\0\0\0\x01\0\0\0\0\0\0\0\0"), None);
        assert_eq!(read_answer(b"??"), None);
        assert_eq!(read_answer(b""), None);
    }
}
