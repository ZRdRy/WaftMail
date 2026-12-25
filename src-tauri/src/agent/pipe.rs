//! Local, per-profile Windows transport. Named pipes have no write half-close, so each
//! direction carries a big-endian length followed by the same JSON as the Unix socket.
use super::{
    cli, pipe_runtime, reply, AppHandle, Failure, Server, IO_TIMEOUT, MAX_REQUEST_BYTES,
    MAX_RESPONSE_BYTES,
};
use sha2::{Digest, Sha256};
use std::ffi::{c_void, CStr};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::null_mut;
use std::time::Duration;
use tauri::Manager;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use tokio::time::{sleep, timeout};
use windows_sys::Win32::Foundation::{LocalFree, ERROR_PIPE_BUSY, HANDLE};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidA, ConvertStringSecurityDescriptorToSecurityDescriptorA, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES,
    SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::System::Pipes::GetNamedPipeClientProcessId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

// Security descriptors and SID strings returned by Win32 are LocalAlloc allocations.
struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = null_mut();
    if sid.is_null() || unsafe { ConvertSidToStringSidA(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let _allocation = Local(text.cast());
    // ConvertSidToStringSidA returns a null-terminated ASCII SID.
    Ok(unsafe { CStr::from_ptr(text.cast()) }
        .to_string_lossy()
        .into_owned())
}

fn process_user(process: HANDLE) -> io::Result<String> {
    let mut token = null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    // The SID returned in TOKEN_USER points inside this same aligned buffer.
    #[repr(C)]
    struct User {
        token: TOKEN_USER,
        sid: [u8; SECURITY_MAX_SID_SIZE as usize],
    }
    let mut user = std::mem::MaybeUninit::<User>::uninit();
    let mut length = 0;
    unsafe {
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            user.as_mut_ptr().cast(),
            size_of::<User>() as u32,
            &mut length,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        sid_text((*user.as_ptr()).token.User.Sid)
    }
}

fn current_user() -> io::Result<String> {
    process_user(unsafe { GetCurrentProcess() })
}

// In addition to the pipe DACL, verify the originating process before accepting a request.
fn client_user(pipe: &NamedPipeServer) -> io::Result<String> {
    let mut pid = 0;
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return Err(io::Error::last_os_error());
    }
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    process_user(process.as_raw_handle())
}

fn name(dir: &Path, user: &str) -> io::Result<String> {
    let mut hash = Sha256::new();
    hash.update(user.as_bytes());
    for unit in dir.canonicalize()?.as_os_str().encode_wide() {
        hash.update(unit.to_le_bytes());
    }
    Ok(format!(r"\\.\pipe\Waft.Agent.{:x}", hash.finalize()))
}

fn bind(name: &str, user: &str, first: bool) -> io::Result<NamedPipeServer> {
    // Explicit owner even for elevated processes. Protected DACL grants only the user access.
    let sddl = format!("O:{user}D:P(A;;GA;;;{user})\0");
    let mut descriptor = null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorA(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let descriptor = Local(descriptor);
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    // The descriptor remains live through CreateNamedPipeW, which copies it.
    unsafe {
        ServerOptions::new()
            .reject_remote_clients(true)
            .first_pipe_instance(first)
            .create_with_security_attributes_raw(name, std::ptr::from_mut(&mut attributes).cast())
    }
}

// Check the actual connected handle before handing a draft to the server. The pipe name
// alone does not establish who created it while Waft was stopped.
fn owner(pipe: &NamedPipeClient) -> io::Result<String> {
    let mut sid = null_mut();
    let mut descriptor = null_mut();
    let result = unsafe {
        GetSecurityInfo(
            pipe.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut sid,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        )
    };
    if result != 0 {
        return Err(io::Error::from_raw_os_error(result as i32));
    }
    let _descriptor = Local(descriptor);
    sid_text(sid)
}

impl Server {
    pub(super) fn start(app: &AppHandle) -> Result<Self, String> {
        let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
        let user = current_user().map_err(|e| e.to_string())?;
        let name = name(&dir, &user).map_err(|e| e.to_string())?;
        let runtime = pipe_runtime();
        let _guard = runtime.enter();
        let mut listener = bind(&name, &user, true).map_err(|e| e.to_string())?;
        let app = app.clone();
        let worker = tauri::async_runtime::spawn(async move {
            loop {
                let connected = listener.connect().await;
                // Keep the name reserved while replacing a connection, including a client
                // that disappeared before ConnectNamedPipe completed.
                let Ok(next) = bind(&name, &user, false) else {
                    break;
                };
                let mut stream = std::mem::replace(&mut listener, next);
                if connected.is_ok() && client_user(&stream).is_ok_and(|sid| sid == user) {
                    let _ = serve(&mut stream, &app).await;
                }
            }
        });
        Ok(Self { worker })
    }
}

async fn serve(stream: &mut NamedPipeServer, app: &AppHandle) -> io::Result<()> {
    let request = timeout(IO_TIMEOUT, async {
        let len = stream.read_u32().await? as usize;
        if len > MAX_REQUEST_BYTES {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut bytes = vec![0; len];
        stream.read_exact(&mut bytes).await?;
        Ok::<_, io::Error>(bytes)
    })
    .await??;
    let bytes = reply(&request, app).await;
    timeout(IO_TIMEOUT, async {
        stream.write_u32(bytes.len() as u32).await?;
        if bytes.len() <= MAX_RESPONSE_BYTES {
            stream.write_all(&bytes).await?;
        }
        // Closing a pipe with pending writes can discard the tail. Wait for the reader.
        stream.read_u8().await
    })
    .await??;
    Ok(())
}

pub(super) async fn exchange(dir: &Path, bytes: &[u8]) -> Result<Vec<u8>, Failure> {
    let user = current_user().map_err(|_| cli::stopped())?;
    let name = name(dir, &user).map_err(|_| cli::stopped())?;
    let mut stream = timeout(IO_TIMEOUT, async {
        loop {
            match ClientOptions::new().open(&name) {
                Ok(pipe) => return Ok(pipe),
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    sleep(Duration::from_millis(10)).await
                }
                Err(_) => return Err(cli::stopped()),
            }
        }
    })
    .await
    .map_err(|_| cli::stopped())??;
    if owner(&stream).map_err(|_| cli::stopped())? != user {
        return Err(cli::stopped());
    }
    timeout(IO_TIMEOUT, async {
        stream.write_u32(bytes.len() as u32).await?;
        stream.write_all(bytes).await
    })
    .await
    .map_err(|_| cli::interrupted())?
    .map_err(|_| cli::interrupted())?;
    timeout(Duration::from_secs(15), async {
        let len = stream.read_u32().await? as usize;
        let mut response = vec![0; len.min(MAX_RESPONSE_BYTES + 1)];
        if len <= MAX_RESPONSE_BYTES {
            stream.read_exact(&mut response).await?;
        }
        stream.write_u8(1).await?;
        Ok::<_, io::Error>(response)
    })
    .await
    .map_err(|_| cli::interrupted())?
    .map_err(|_| cli::interrupted())
}
