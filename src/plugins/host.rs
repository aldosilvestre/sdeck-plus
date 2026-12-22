//! Supervised one-request child process: JSON line in, bounded JSON line out.
//!
//! Process separation is not sandboxing: the child runs with the user's privileges.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use super::manifest::{Settings, PROTOCOL_VERSION};
use super::PluginError;

/// Largest accepted stdout of one invocation.
pub const MAX_STDOUT_BYTES: usize = 16 * 1024;
/// Stderr kept for diagnostics; the rest is drained and dropped.
pub const MAX_STDERR_BYTES: usize = 4096;
/// Longest accepted message/error text in a response.
pub const MAX_MESSAGE_CHARS: usize = 512;
/// Longest total time a caller may grant one invocation.
pub const MAX_TIMEOUT: Duration = Duration::from_secs(60);
/// Most ticks of one dial turn an invocation can carry; the host adds up the turns of a spin
/// that wait together, and none comes near this.
pub const MAX_DIAL_TICKS: u32 = 10_000;

/// How far and which way the dial turned, for an action a dial turn runs.
#[derive(Debug, Serialize)]
pub(super) struct DialTurn {
    /// `clockwise` or `counterclockwise`.
    pub direction: &'static str,
    /// How many ticks, at least 1.
    pub ticks: u32,
}

/// Request written as one JSON line on the child's stdin.
#[derive(Debug, Serialize)]
pub(super) struct Request<'a> {
    pub protocol_version: u32,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub request_id: &'a str,
    pub action: &'a str,
    pub settings: &'a Settings,
    /// Present only when a dial turn runs the action, so every other request is unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dial: Option<DialTurn>,
}

/// Query written as one JSON line on the child's stdin. It names a value, not an action.
#[derive(Debug, Serialize)]
pub(super) struct QueryRequest<'a> {
    pub protocol_version: u32,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub request_id: &'a str,
    pub value: &'a str,
    pub settings: &'a Settings,
}

/// Longest accepted headline of a reported value.
pub const MAX_HEADLINE_CHARS: usize = 32;
/// Longest accepted detail line of a reported value.
pub const MAX_DETAIL_CHARS: usize = 64;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    protocol_version: u32,
    request_id: String,
    ok: bool,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

/// Result of a successful invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvokeOutcome {
    pub request_id: String,
    pub message: Option<String>,
    /// Lossy, truncated stderr of the child.
    pub diagnostics: String,
}

pub(super) struct RawOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Exit status, UTF-8, exactly one JSON line, protocol version and request id: everything the
/// invoke and query responses have in common. Returns the parsed body and the stderr text.
fn parse_envelope<T: serde::de::DeserializeOwned>(
    output: RawOutput,
    request_id: &str,
    envelope: impl FnOnce(&T) -> (u32, &str),
) -> Result<(T, String), PluginError> {
    let diagnostics = String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.success {
        return Err(PluginError::NonZeroExit {
            code: output.code,
            diagnostics,
        });
    }
    let malformed = |message: &str| PluginError::MalformedResponse(message.to_owned());
    let text = std::str::from_utf8(&output.stdout).map_err(|_| malformed("stdout is not UTF-8"))?;
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let line = lines.next().ok_or_else(|| malformed("empty response"))?;
    if lines.next().is_some() {
        return Err(malformed("stdout must contain exactly one JSON line"));
    }
    let body: T = serde_json::from_str(line)
        .map_err(|error| PluginError::MalformedResponse(error.to_string()))?;
    let (version, id) = envelope(&body);
    if version != PROTOCOL_VERSION {
        return Err(malformed("unsupported response protocol_version"));
    }
    if id != request_id {
        return Err(PluginError::RequestIdMismatch);
    }
    Ok((body, diagnostics))
}

fn check_message(text: &Option<String>) -> Result<(), PluginError> {
    match text {
        Some(text) if text.chars().count() > MAX_MESSAGE_CHARS => Err(
            PluginError::MalformedResponse("message exceeds the length limit".into()),
        ),
        _ => Ok(()),
    }
}

fn reported(error: Option<String>) -> PluginError {
    PluginError::Reported(error.unwrap_or_else(|| "plugin reported failure".into()))
}

pub(super) fn parse_response(
    output: RawOutput,
    request_id: &str,
) -> Result<InvokeOutcome, PluginError> {
    let (response, diagnostics) =
        parse_envelope::<Response>(output, request_id, |r| (r.protocol_version, &r.request_id))?;
    check_message(&response.message)?;
    check_message(&response.error)?;
    if response.ok {
        Ok(InvokeOutcome {
            request_id: response.request_id,
            message: response.message,
            diagnostics,
        })
    } else {
        Err(reported(response.error))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct QueryResponse {
    protocol_version: u32,
    request_id: String,
    ok: bool,
    #[serde(default)]
    value: Option<ValueBody>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ValueBody {
    headline: String,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    level: Option<u8>,
}

/// The value a plugin reported for a `query`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryOutcome {
    /// 1-32 printable characters.
    pub headline: String,
    /// At most 64 printable characters.
    pub detail: Option<String>,
    /// An integer from 0 to 100, for a bar or gauge.
    pub level: Option<u8>,
}

pub(super) fn parse_query_response(
    output: RawOutput,
    request_id: &str,
) -> Result<QueryOutcome, PluginError> {
    let (response, _) = parse_envelope::<QueryResponse>(output, request_id, |r| {
        (r.protocol_version, &r.request_id)
    })?;
    check_message(&response.error)?;
    if !response.ok {
        return Err(reported(response.error));
    }
    let malformed = |message: &str| PluginError::MalformedResponse(message.to_owned());
    let body = response
        .value
        .ok_or_else(|| malformed("a successful query needs a `value`"))?;
    let printable =
        |text: &str, max: usize| text.chars().count() <= max && !text.chars().any(char::is_control);
    if body.headline.is_empty() || !printable(&body.headline, MAX_HEADLINE_CHARS) {
        return Err(malformed("headline must be 1-32 printable characters"));
    }
    if body
        .detail
        .as_deref()
        .is_some_and(|text| !printable(text, MAX_DETAIL_CHARS))
    {
        return Err(malformed("detail must be at most 64 printable characters"));
    }
    if body.level.is_some_and(|level| level > 100) {
        return Err(malformed("level must be an integer from 0 to 100"));
    }
    Ok(QueryOutcome {
        headline: body.headline,
        detail: body.detail,
        level: body.level,
    })
}

#[cfg(not(target_os = "linux"))]
pub(super) fn run(_: &Path, _: &Path, _: &[u8], _: Duration) -> Result<RawOutput, PluginError> {
    Err(PluginError::Spawn(
        "plugin execution is only supported on Linux".into(),
    ))
}

/// Captures one pipe without blocking, keeping at most `keep` bytes.
#[cfg(target_os = "linux")]
struct Pipe<R> {
    reader: Option<R>,
    buf: Vec<u8>,
    keep: usize,
    overflow: bool,
}

#[cfg(target_os = "linux")]
impl<R: Read + std::os::fd::AsRawFd> Pipe<R> {
    fn new(reader: R, keep: usize) -> Result<Self, PluginError> {
        let fd = reader.as_raw_fd();
        // SAFETY: `fd` is a valid descriptor owned by `reader`, which outlives both calls.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        // SAFETY: as above; only adds O_NONBLOCK to the existing flags.
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(PluginError::Spawn("cannot configure child pipe".into()));
        }
        Ok(Self {
            reader: Some(reader),
            buf: Vec::new(),
            keep,
            overflow: false,
        })
    }

    /// Reads everything currently available; closes the pipe at EOF.
    fn drain(&mut self) -> Result<(), PluginError> {
        let Some(reader) = self.reader.as_mut() else {
            return Ok(());
        };
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => {
                    self.reader = None;
                    return Ok(());
                }
                Ok(n) => {
                    let room = self.keep.saturating_sub(self.buf.len());
                    self.buf.extend_from_slice(&chunk[..n.min(room)]);
                    self.overflow |= n > room;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => return Err(PluginError::Io(error.to_string())),
            }
        }
    }

    fn fd(&self) -> Option<i32> {
        self.reader.as_ref().map(std::os::fd::AsRawFd::as_raw_fd)
    }
}

/// Kills the whole process group and reaps the child, on every exit path.
#[cfg(target_os = "linux")]
struct Supervised {
    child: std::process::Child,
}

#[cfg(target_os = "linux")]
impl Supervised {
    fn kill_group(&self) {
        // SAFETY: plain syscall. The child leads its own process group (pgid == pid) and a group
        // id cannot be recycled while any member, including leaked descendants, is alive.
        unsafe { libc::kill(-(self.child.id() as i32), libc::SIGKILL) };
    }
}

#[cfg(target_os = "linux")]
impl Drop for Supervised {
    fn drop(&mut self) {
        self.kill_group();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(target_os = "linux")]
fn wait_readable(fds: &[i32], wait: Duration) {
    let millis = wait.as_millis().clamp(1, 25) as i32;
    if fds.is_empty() {
        std::thread::sleep(Duration::from_millis(millis as u64));
        return;
    }
    let mut polls: Vec<libc::pollfd> = fds
        .iter()
        .map(|&fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    // SAFETY: `polls` is a valid, exclusively borrowed array of `polls.len()` pollfd entries.
    unsafe { libc::poll(polls.as_mut_ptr(), polls.len() as libc::nfds_t, millis) };
}

#[cfg(target_os = "linux")]
pub(super) fn run(
    executable: &Path,
    dir: &Path,
    request: &[u8],
    timeout: Duration,
) -> Result<RawOutput, PluginError> {
    use std::io::Write;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    const FORWARDED_ENV: [&str; 8] = [
        "PATH",
        "HOME",
        "LANG",
        "XDG_RUNTIME_DIR",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "WAYLAND_DISPLAY",
        "DBUS_SESSION_BUS_ADDRESS",
    ];
    let deadline = Instant::now() + timeout;
    let mut command = Command::new(executable);
    command
        .current_dir(dir)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    for key in FORWARDED_ENV {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    let mut supervised = Supervised {
        child: command
            .spawn()
            .map_err(|error| PluginError::Spawn(error.to_string()))?,
    };
    // The request fits the pipe buffer, so this never blocks; a child that ignores stdin is fine.
    if let Some(mut stdin) = supervised.child.stdin.take() {
        if let Err(error) = stdin.write_all(request) {
            if error.kind() != std::io::ErrorKind::BrokenPipe {
                return Err(PluginError::Io(error.to_string()));
            }
        }
    }
    let stdout = supervised
        .child
        .stdout
        .take()
        .ok_or_else(|| PluginError::Spawn("no stdout".into()))?;
    let stderr = supervised
        .child
        .stderr
        .take()
        .ok_or_else(|| PluginError::Spawn("no stderr".into()))?;
    let mut out = Pipe::new(stdout, MAX_STDOUT_BYTES)?;
    let mut err = Pipe::new(stderr, MAX_STDERR_BYTES)?;
    loop {
        let exited = supervised
            .child
            .try_wait()
            .map_err(|error| PluginError::Io(error.to_string()))?;
        if let Some(status) = exited {
            // Descendants may still hold the pipes: kill them, then take what is buffered.
            supervised.kill_group();
            out.drain()?;
            err.drain()?;
            if out.overflow {
                return Err(PluginError::OutputTooLarge);
            }
            return Ok(RawOutput {
                success: status.success(),
                code: status.code(),
                stdout: out.buf,
                stderr: err.buf,
            });
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(PluginError::Timeout);
        }
        let open: Vec<i32> = [out.fd(), err.fd()].into_iter().flatten().collect();
        wait_readable(&open, remaining);
        out.drain()?;
        err.drain()?;
        if out.overflow {
            return Err(PluginError::OutputTooLarge);
        }
    }
}
