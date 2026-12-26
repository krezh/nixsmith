use std::collections::VecDeque;
use std::io;
use std::process::Stdio;

use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use crate::EngineError;

const CLIENT_MAGIC: u64 = 0x6e69_7863;
const DAEMON_MAGIC: u64 = 0x6478_696f;
/// 1.37, which Nix has had since 2.20. Newer daemons still speak it.
const VERSION: u64 = 1 << 8 | 37;
/// Far more than Nix sends in one piece.
const MAX_TEXT: u64 = 64 * 1024 * 1024;
const MAX_PRINTED: usize = 10;

/// What the daemon sends while it works.
mod message {
    pub const LAST: u64 = 0x616c_7473;
    pub const ERROR: u64 = 0x6378_7470;
    pub const NEXT: u64 = 0x6f6c_6d67;
    pub const START_ACTIVITY: u64 = 0x5354_5254;
    pub const STOP_ACTIVITY: u64 = 0x5354_4f50;
    pub const RESULT: u64 = 0x5253_4c54;
}

/// What the output of a build arrives as, also that of a hook that runs after it.
const LOG_LINES: [u64; 2] = [101, 107];

/// A daemon of its own for one task. It stops when this is dropped, with what it was building.
pub struct Connection {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    /// What was written since the last answer.
    request: Vec<u8>,
    /// What Nix last printed. Some problems are only mentioned there.
    printed: VecDeque<String>,
    _daemon: Child,
}

impl Connection {
    /// With `--stdio`, the daemon trusts whoever started it. Only then does it accept
    /// derivations that are not in its store.
    pub async fn open(store: Option<&str>) -> Result<Self, EngineError> {
        let mut command = Command::new("nix-daemon");
        command.arg("--stdio");
        if let Some(store) = store {
            command.args(["--store", store]);
        }
        let mut daemon = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let (Some(input), Some(output)) = (daemon.stdin.take(), daemon.stdout.take()) else {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe).into());
        };
        let mut connection = Self {
            input,
            output: BufReader::new(output),
            request: Vec::new(),
            printed: VecDeque::new(),
            _daemon: daemon,
        };
        connection.greet().await?;
        Ok(connection)
    }

    async fn greet(&mut self) -> Result<(), EngineError> {
        self.number(CLIENT_MAGIC);
        self.number(VERSION);
        self.send().await?;
        if self.read_number().await? != DAEMON_MAGIC {
            return Err(EngineError::Protocol("it is not a daemon".into()));
        }
        let version = self.read_number().await?;
        if version >> 8 != VERSION >> 8 || version < VERSION {
            let version = format!("version {}.{} is too old", version >> 8, version & 0xff);
            return Err(EngineError::Protocol(version));
        }
        // Two obsolete settings.
        self.number(0);
        self.number(0);
        self.send().await?;
        self.read_text().await?; // The version of Nix.
        self.read_number().await?; // Whether it trusts this client.
        self.wait().await
    }

    pub fn number(&mut self, number: u64) {
        self.request.extend(number.to_le_bytes());
    }

    pub fn count(&mut self, count: usize) {
        self.number(count as u64);
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        self.count(bytes.len());
        self.request.extend(bytes);
        let padded = self.request.len() + padding(bytes.len());
        self.request.resize(padded, 0);
    }

    async fn send(&mut self) -> Result<(), EngineError> {
        self.input.write_all(&self.request).await?;
        self.input.flush().await?;
        self.request.clear();
        Ok(())
    }

    pub async fn read_number(&mut self) -> Result<u64, EngineError> {
        Ok(self.output.read_u64_le().await?)
    }

    pub async fn read_text(&mut self) -> Result<String, EngineError> {
        let length = self.read_number().await?;
        if length > MAX_TEXT {
            return Err(EngineError::Protocol(format!("a text of {length} bytes")));
        }
        let length = length as usize;
        let mut bytes = vec![0; length + padding(length)];
        self.output.read_exact(&mut bytes).await?;
        bytes.truncate(length);
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Sends the request, and waits until the daemon has done it. Its answer comes after this.
    pub async fn wait(&mut self) -> Result<(), EngineError> {
        self.wait_with(&|_| {}).await
    }

    /// The same, and calls `log` with each line that a build prints.
    pub async fn wait_with(&mut self, log: &dyn Fn(&str)) -> Result<(), EngineError> {
        self.send().await?;
        loop {
            match self.read_number().await? {
                message::LAST => return Ok(()),
                message::ERROR => return Err(EngineError::Daemon(self.read_error().await?)),
                message::NEXT => {
                    let text = self.read_text().await?;
                    self.printed.truncate(MAX_PRINTED - 1);
                    self.printed.push_front(text);
                }
                message::START_ACTIVITY => {
                    self.read_numbers(3).await?; // Id, level and type.
                    self.read_text().await?;
                    self.read_fields().await?;
                    self.read_number().await?; // The activity it is part of.
                }
                message::STOP_ACTIVITY => self.read_numbers(1).await?,
                message::RESULT => {
                    self.read_number().await?; // Id of the activity.
                    let kind = self.read_number().await?;
                    let text = self.read_fields().await?;
                    if LOG_LINES.contains(&kind) {
                        log(&text);
                    }
                }
                other => {
                    return Err(EngineError::Protocol(format!("message {other:#x}")));
                }
            }
        }
    }

    /// The last messages, oldest first.
    pub fn printed(&self) -> String {
        let lines: Vec<&str> = self
            .printed
            .iter()
            .rev()
            .map(|line| line.trim_end())
            .collect();
        lines.join("\n")
    }

    async fn read_numbers(&mut self, count: usize) -> Result<(), EngineError> {
        for _ in 0..count {
            self.read_number().await?;
        }
        Ok(())
    }

    /// Returns the last text in them.
    async fn read_fields(&mut self) -> Result<String, EngineError> {
        let mut text = String::new();
        for _ in 0..self.read_number().await? {
            match self.read_number().await? {
                0 => drop(self.read_number().await?),
                1 => text = self.read_text().await?,
                other => return Err(EngineError::Protocol(format!("field type {other}"))),
            }
        }
        Ok(text)
    }

    async fn read_error(&mut self) -> Result<String, EngineError> {
        self.read_text().await?; // Always "Error".
        self.read_number().await?; // The level.
        self.read_text().await?; // Obsolete.
        let message = self.read_text().await?;
        self.read_number().await?; // Whether a position follows, which is obsolete too.
        for _ in 0..self.read_number().await? {
            self.read_number().await?;
            self.read_text().await?;
        }
        Ok(message)
    }
}

/// Texts are filled up to a multiple of eight bytes.
fn padding(length: usize) -> usize {
    length.next_multiple_of(8) - length
}
