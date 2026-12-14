// The native client's `Waft agent …`, included into `agent::cli` right after the desktop's
// cli.rs, so it runs that file's `HELP`, `parse`, `Request::validate`, `call` and output as
// they are. Only two things differ, both because a development build has no fixed data
// directory (a production build, crate::identity, is the desktop's: no `--data-dir` reaches the
// desktop's data directory as `Waft agent …` does, and the command shown is the desktop's):
//
// - The command is `waftmail-native --data-dir DIR agent …` (the desktop's is `Waft agent …`):
//   everything after `agent` is the desktop's, word for word.
// - `call` is given the data directory where the desktop gives its bundle identifier. It
//   looks for the socket at `~/Library/Application Support/<identifier>/agent/sock`; with an
//   absolute directory, `Path::join` replaces the base, so the socket is `DIR/agent/sock`, the
//   one the native client listens on. The installed app's directories (`app.waftmail…`, which
//   main.rs refuses for `--data-dir` too) are refused before anything is opened, so this build
//   can never reach the shipping app's socket.

/// `run_if_requested` for the native client: `args` without the program name. `None` when they
/// don't ask for the agent command, so the window starts.
pub(crate) fn run_native_if_requested(args: &[std::ffi::OsString]) -> Option<i32> {
    match args {
        [flag, dir, command, rest @ ..] if flag == "--data-dir" && command == "agent" => {
            Some(run_native(Some(dir.as_os_str()), rest))
        }
        [command, rest @ ..] if command == "agent" => Some(run_native(None, rest)),
        _ => None,
    }
}

/// `run_if_requested` after its `agent` check, line for line.
fn run_native(data_dir: Option<&OsStr>, args: &[std::ffi::OsString]) -> i32 {
    let args = args
        .iter()
        .cloned()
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
        call(&native_identifier(data_dir)?, request).map(Some)
    });
    let (value, exit) = match result {
        Ok(None) => return i32::from(io::stdout().write_all(HELP.as_bytes()).is_err()),
        Ok(Some(value)) => {
            let code = i32::from(value["ok"].as_bool() != Some(true));
            (value, code)
        }
        Err(error) => {
            let code = if error.code == "invalid_request" { 2 } else { 1 };
            (response(Err(error)), code)
        }
    };
    let mut out = io::stdout().lock();
    if serde_json::to_writer(&mut out, &value).is_err() || out.write_all(b"\n").is_err() {
        return 1;
    }
    exit
}

/// Whether `dir` goes through the installed app's data directory (`app.waftmail.desktop` and
/// its siblings), which the native client never uses.
pub(crate) fn installed_app_directory(dir: &std::path::Path) -> bool {
    dir.components().any(|c| c.as_os_str().to_string_lossy().starts_with("app.waftmail"))
}

/// What `call` is given for the native data directory (see the top of this file): the
/// directory made absolute, as given (resolving links could make the socket path longer than
/// the 104 bytes macOS allows, `/var` being `/private/var`), once neither it nor what its links
/// lead to is the installed app's. Anything else answers as a Waft that isn't running.
fn native_identifier(data_dir: Option<&OsStr>) -> Result<String, Failure> {
    let stopped = || Failure::new("unavailable", "Start Waft and enable Agent Access in settings.");
    let refuse = |dir: &std::path::Path| {
        eprintln!("{} belongs to the installed Waft; the native client never uses it", dir.display());
        stopped()
    };
    let Some(data_dir) = data_dir else {
        // The desktop's identifier: `call` finds its socket as the desktop's command does. A
        // test's stand-in home (crate::identity) gives its own directory instead.
        return match crate::identity::production_data_dir() {
            Some(dir) if crate::identity::stand_in_home().is_some() => dir.to_str().map(str::to_owned).ok_or_else(stopped),
            Some(_) => Ok(crate::identity::DESKTOP_IDENTIFIER.to_owned()),
            None => Err(stopped()),
        };
    };
    let dir = std::path::Path::new(data_dir);
    if crate::identity::is_production_data_dir(dir) {
        let dir = std::path::absolute(dir).map_err(|_| stopped())?;
        return dir.to_str().map(str::to_owned).ok_or_else(stopped);
    }
    if installed_app_directory(dir) {
        return Err(refuse(dir));
    }
    let dir = std::path::absolute(dir).map_err(|_| stopped())?;
    let resolved = dir.canonicalize().map_err(|_| stopped())?;
    if installed_app_directory(&resolved) {
        return Err(refuse(&resolved));
    }
    dir.to_str().map(str::to_owned).ok_or_else(stopped)
}

/// `command_prefix` for the native client: this program and its data directory, quoted for a
/// shell as the desktop quotes its path, then `agent`.
pub(crate) fn native_command_prefix(data_dir: &std::path::Path) -> Result<String, String> {
    let desktop = super::command_prefix()?;
    // The production identity on the desktop's own data directory: the desktop's command.
    if crate::identity::PRODUCTION_BUILD && crate::identity::is_production_data_dir(data_dir) {
        return Ok(desktop);
    }
    let program = desktop.strip_suffix(" agent").ok_or("Agent command path is unavailable")?;
    let dir = data_dir.to_str().ok_or("Agent command path is not UTF-8")?;
    Ok(format!("{program} --data-dir '{}' agent", dir.replace('\'', "'\\''")))
}

/// One request to the native client's socket for `data_dir`, as the command sends it.
#[cfg(test)]
pub(super) fn request_at(data_dir: &std::path::Path, request: Request) -> Result<Value, Failure> {
    call(&native_identifier(Some(data_dir.as_os_str()))?, request)
}

/// The desktop's `run_if_requested` itself, for the test that runs the desktop's command line
/// against the native client (tests/agent_cli.rs). The installed app's identifiers are refused.
pub(crate) fn desktop_run_if_requested(identifier: &str) -> Option<i32> {
    if identifier.starts_with("app.waftmail") || std::path::Path::new(identifier).is_absolute() {
        return Some(1);
    }
    run_if_requested(identifier)
}
