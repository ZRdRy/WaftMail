#[cfg(unix)]
use super::{private_directory, socket_path};
use super::{
    response, Failure, Request, RequestFrame, MAX_DRAFT_BYTES, MAX_RESPONSE_BYTES, VERSION,
};
use serde_json::Value;
use std::{
    ffi::OsStr,
    io::{self, IsTerminal, Read, Write},
    path::{Path, PathBuf},
};
#[cfg(unix)]
use std::{net::Shutdown, os::unix::net::UnixStream, time::Duration};

const HELP: &str = "\
Usage: Waft agent <command>

  accounts
  list [--unread] [--limit N] [--before CURSOR]
  search QUERY [--unread] [--limit N]
  read MESSAGE_ID [--offset N]
  draft reply MESSAGE_ID < BODY.txt
  draft show DRAFT_ID
  draft update DRAFT_ID --revision REVISION < BODY.txt
  draft open DRAFT_ID

Responses are JSON by default. Pass --json explicitly at the end if desired.
List and search cover all authorized mailboxes. Each result includes accountId.
List reads the Inbox. Search uses Waft's local mail index.
Draft text is UTF-8 on stdin. Review and send drafts in Waft.
";

pub(crate) fn run_if_requested(identifier: &str) -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(OsStr::new("agent")) {
        return None;
    }
    Some(run(args, || {
        #[cfg(target_os = "macos")]
        let base = std::env::home_dir().map(|home| home.join("Library/Application Support"));
        #[cfg(windows)]
        let base = std::env::var_os("APPDATA").map(PathBuf::from);
        #[cfg(all(unix, not(target_os = "macos")))]
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| std::env::home_dir().map(|home| home.join(".local/share")));
        Ok(base.ok_or_else(stopped)?.join(identifier))
    }))
}

pub(super) fn run(
    args: impl Iterator<Item = std::ffi::OsString>,
    data_dir: impl FnOnce() -> Result<PathBuf, Failure>,
) -> i32 {
    // Release builds use the Windows GUI subsystem. Keep redirected handles for
    // automated callers and attach to the parent for interactive console output.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::{
            AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
        };
        if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
    let args = args
        .map(|arg| arg.into_string().map_err(|_| Failure::invalid()))
        .collect::<Result<Vec<_>, _>>();
    let result = args.and_then(|mut args| {
        if args.len() > 1 && args.last().is_some_and(|arg| arg == "--json") {
            args.pop();
        }
        if args.is_empty() || matches!(args.as_slice(), [arg] if arg == "--help" || arg == "-h") {
            return Ok(None);
        }
        let stdin = io::stdin();
        let mut input = (!stdin.is_terminal()).then(|| stdin.lock());
        let request = parse(&args, input.as_mut().map(|reader| reader as &mut dyn Read))?;
        request.validate()?;
        call(&data_dir()?, request).map(Some)
    });
    let (value, exit) = match result {
        Ok(None) => return i32::from(io::stdout().write_all(HELP.as_bytes()).is_err()),
        Ok(Some(value)) => {
            let code = i32::from(value["ok"].as_bool() != Some(true));
            (value, code)
        }
        Err(error) => {
            let code = if error.code == "invalid_request" {
                2
            } else {
                1
            };
            (response(Err(error)), code)
        }
    };
    let mut out = io::stdout().lock();
    if serde_json::to_writer(&mut out, &value).is_err() || out.write_all(b"\n").is_err() {
        return 1;
    }
    exit
}

pub(super) fn parse(args: &[String], input: Option<&mut dyn Read>) -> Result<Request, Failure> {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["accounts"] => Ok(Request::Accounts),
        ["list", options @ ..] => {
            let (limit, unread, before) = list_options(options, true)?;
            Ok(Request::List {
                limit,
                unread,
                before,
            })
        }
        ["search", query, options @ ..] => {
            let (limit, unread, _) = list_options(options, false)?;
            Ok(Request::Search {
                query: (*query).into(),
                limit,
                unread,
            })
        }
        ["read", id] => Ok(Request::Read {
            message_id: (*id).into(),
            offset: 0,
        }),
        ["read", id, "--offset", offset] => Ok(Request::Read {
            message_id: (*id).into(),
            offset: offset.parse().map_err(|_| Failure::invalid())?,
        }),
        ["draft", "reply", id] => Ok(Request::DraftReply {
            message_id: (*id).into(),
            body: draft_text(input)?,
        }),
        ["draft", "show", id] => Ok(Request::DraftShow {
            draft_id: (*id).into(),
        }),
        ["draft", "update", id, "--revision", revision] => Ok(Request::DraftUpdate {
            draft_id: (*id).into(),
            revision: (*revision).into(),
            body: draft_text(input)?,
        }),
        ["draft", "open", id] => Ok(Request::DraftOpen {
            draft_id: (*id).into(),
        }),
        _ => Err(Failure::invalid()),
    }
}

fn list_options(
    options: &[&str],
    allow_cursor: bool,
) -> Result<(u32, bool, Option<String>), Failure> {
    let mut limit = None;
    let mut unread = false;
    let mut before = None;
    let mut options = options.iter().copied();
    while let Some(option) = options.next() {
        match option {
            "--limit" if limit.is_none() => {
                let value = options.next().ok_or(Failure::invalid())?;
                limit = Some(value.parse().map_err(|_| Failure::invalid())?);
            }
            "--unread" if !unread => unread = true,
            "--before" if allow_cursor && before.is_none() => {
                before = Some(options.next().ok_or(Failure::invalid())?.to_owned());
            }
            _ => return Err(Failure::invalid()),
        }
    }
    Ok((limit.unwrap_or(20), unread, before))
}

fn draft_text(input: Option<&mut dyn Read>) -> Result<String, Failure> {
    let mut text = String::new();
    let failure = || {
        Failure::new(
            "invalid_request",
            "Pass non-empty UTF-8 draft text (up to 64 KiB) on stdin.",
        )
    };
    input
        .ok_or_else(failure)?
        .take(MAX_DRAFT_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| failure())?;
    if text.len() > MAX_DRAFT_BYTES || text.trim().is_empty() {
        return Err(failure());
    }
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

pub(super) fn stopped() -> Failure {
    Failure::new(
        "unavailable",
        "Start Waft and enable Agent Access in settings.",
    )
}

pub(super) fn interrupted() -> Failure {
    Failure::new(
        "transport_error",
        "The request was interrupted. Check the draft in Waft before retrying a write.",
    )
}

fn call(data: &Path, request: Request) -> Result<Value, Failure> {
    let read_only = matches!(
        &request,
        Request::Accounts | Request::List { .. } | Request::Search { .. } | Request::Read { .. }
    );
    let bytes = serde_json::to_vec(&RequestFrame {
        version: VERSION,
        request,
    })
    .map_err(|_| Failure::invalid())?;
    if bytes.len() > super::MAX_REQUEST_BYTES {
        return Err(Failure::invalid());
    }
    let buffer = exchange(data, &bytes)?;
    if buffer.len() > MAX_RESPONSE_BYTES {
        return Err(Failure::new(
            "response_too_large",
            "Use a smaller list limit or a more specific search.",
        ));
    }
    if buffer.is_empty() && read_only {
        // Revoking Agent Access aborts the listener task. A read that connected just
        // before shutdown can therefore see EOF instead of a protocol response.
        // Report that state as unavailable. Writes keep transport_error because
        // their server-side outcome may be unknown and must not be retried blindly.
        return Err(stopped());
    }
    let result: Value = serde_json::from_slice(&buffer).map_err(|_| interrupted())?;
    if result["apiVersion"] != VERSION || !result["ok"].is_boolean() {
        return Err(interrupted());
    }
    Ok(result)
}

#[cfg(unix)]
fn exchange(data: &Path, bytes: &[u8]) -> Result<Vec<u8>, Failure> {
    let path = socket_path(data);
    private_directory(path.parent().ok_or_else(stopped)?).map_err(|_| stopped())?;
    let mut stream = UnixStream::connect(path).map_err(|_| stopped())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .map_err(|_| interrupted())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(4)))
        .map_err(|_| interrupted())?;
    stream.write_all(bytes).map_err(|_| interrupted())?;
    stream
        .shutdown(Shutdown::Write)
        .map_err(|_| interrupted())?;
    let mut buffer = Vec::new();
    stream
        .take(MAX_RESPONSE_BYTES as u64 + 1)
        .read_to_end(&mut buffer)
        .map_err(|_| interrupted())?;
    Ok(buffer)
}

#[cfg(windows)]
fn exchange(data: &Path, bytes: &[u8]) -> Result<Vec<u8>, Failure> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| stopped())?;
    runtime.block_on(super::pipe::exchange(data, bytes))
}
