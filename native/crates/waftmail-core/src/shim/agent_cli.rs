// The native CLI uses the desktop parser and output with the selected profile directory.
// Resolve it lazily so help and argument validation work without a running app.

/// `run_if_requested` for the native client: `args` without the program name. `None` when they
/// don't ask for the agent command, so the window starts.
pub(crate) fn run_native_if_requested(args: &[std::ffi::OsString]) -> Option<i32> {
    match args {
        [flag, dir, command, rest @ ..] if flag == "--data-dir" && command == "agent" => {
            Some(run(rest.iter().cloned(), || native_directory(Some(dir.as_os_str()))))
        }
        [command, rest @ ..] if command == "agent" => Some(run(rest.iter().cloned(), || native_directory(None))),
        _ => None,
    }
}

/// Whether `dir` goes through the installed app's data directory (`app.waftmail.desktop` and
/// its siblings), which the native client never uses.
pub(crate) fn installed_app_directory(dir: &std::path::Path) -> bool {
    dir.components().any(|component| {
        let name = component.as_os_str().to_string_lossy();
        if cfg!(windows) { name.to_ascii_lowercase().starts_with("app.waftmail") } else { name.starts_with("app.waftmail") }
    })
}

/// What `call` is given for the native data directory (see the top of this file): the
/// directory made absolute, as given (resolving links could make the socket path longer than
/// the 104 bytes macOS allows, `/var` being `/private/var`), once neither it nor what its links
/// lead to is the installed app's. Anything else answers as a Waft that isn't running.
fn native_directory(data_dir: Option<&OsStr>) -> Result<PathBuf, Failure> {
    let refuse = |dir: &std::path::Path| {
        eprintln!("{} belongs to the installed Waft; the native client never uses it", dir.display());
        stopped()
    };
    let Some(data_dir) = data_dir else {
        return crate::identity::production_data_dir().ok_or_else(stopped);
    };
    let dir = std::path::Path::new(data_dir);
    if crate::identity::is_production_data_dir(dir) {
        let dir = std::path::absolute(dir).map_err(|_| stopped())?;
        return Ok(dir);
    }
    if installed_app_directory(dir) {
        return Err(refuse(dir));
    }
    let dir = std::path::absolute(dir).map_err(|_| stopped())?;
    let resolved = dir.canonicalize().map_err(|_| stopped())?;
    if installed_app_directory(&resolved) {
        return Err(refuse(&resolved));
    }
    Ok(dir)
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
    // Use a normal drive path in copied PowerShell commands when Windows can represent it.
    #[cfg(windows)]
    let data_dir = dunce::simplified(data_dir);
    let dir = data_dir.to_str().ok_or("Agent command path is not UTF-8")?;
    Ok(format!("{program} --data-dir {} agent", super::quote_argument(dir)))
}

/// One request to the native client's socket for `data_dir`, as the command sends it.
#[cfg(test)]
pub(super) fn request_at(data_dir: &std::path::Path, request: Request) -> Result<Value, Failure> {
    call(&native_directory(Some(data_dir.as_os_str()))?, request)
}

/// The desktop's `run_if_requested` itself, for the test that runs the desktop's command line
/// against the native client (tests/agent_cli.rs). The installed app's identifiers are refused.
pub(crate) fn desktop_run_if_requested(identifier: &str) -> Option<i32> {
    if identifier.starts_with("app.waftmail") || std::path::Path::new(identifier).is_absolute() {
        return Some(1);
    }
    run_if_requested(identifier)
}
