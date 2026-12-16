//! A single writer owns the application logs, including child process diagnostics.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::PathBuf,
    sync::Mutex,
};
use tracing::level_filters::LevelFilter;

struct Rolling {
    dir: PathBuf,
    file: Option<File>,
    size: u64,
    limit: u64,
    archives: usize,
}

impl Rolling {
    fn new(dir: PathBuf, limit: u64, archives: usize) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let mut sink = Self {
            dir,
            file: None,
            size: 0,
            limit,
            archives,
        };
        sink.open()?;
        Ok(sink)
    }

    fn path(&self, index: usize) -> PathBuf {
        self.dir.join(if index == 0 {
            "lab-vision.log".into()
        } else {
            format!("lab-vision.{index}.log")
        })
    }

    fn open(&mut self) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(self.path(0))?;
        self.size = file.metadata()?.len();
        self.file = Some(file);
        Ok(())
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.size > 0 && self.size + bytes.len() as u64 > self.limit {
            // Close before renaming so rotation also works on Windows.
            self.file.take();
            for index in (0..self.archives).rev() {
                match fs::rename(self.path(index), self.path(index + 1)) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
            }
            self.open()?;
        }
        if let Some(file) = &mut self.file {
            file.write_all(bytes)?;
            self.size += bytes.len() as u64;
        }
        Ok(())
    }
}

struct Output(Option<Rolling>);
impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let _ = io::stderr().write_all(bytes);
        if let Some(log) = &mut self.0
            && let Err(e) = log.append(bytes)
        {
            self.0 = None;
            let _ = writeln!(io::stderr(), "Log file disabled: {e}");
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn init() {
    let level = std::env::var("LAB_VISION_LOG_LEVEL")
        .unwrap_or_else(|_| "info".into())
        .parse::<LevelFilter>()
        .unwrap_or_else(|_| {
            eprintln!("Invalid LAB_VISION_LOG_LEVEL; using INFO");
            LevelFilter::INFO
        });
    let dir = std::env::var_os("LAB_VISION_LOG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_exe().unwrap().with_file_name("logs"));
    let sink = Rolling::new(dir.clone(), 10 * 1024 * 1024, 5)
        .map_err(|e| eprintln!("Cannot open {}: {e}. Console logging only.", dir.display()))
        .ok();
    let enabled = sink.is_some();
    use tracing_subscriber::{filter::Targets, prelude::*};
    let targets = Targets::new()
        .with_target("lab_vision", level)
        .with_target("device", level);
    tracing_subscriber::registry()
        .with(targets)
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(Mutex::new(Output(sink))),
        )
        .init();
    tracing::info!(version=env!("CARGO_PKG_VERSION"),pid=std::process::id(),%level,file_logging=enabled, directory=%dir.display(),"service starting");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotation_keeps_newest_and_appends_after_restart() {
        let dir = std::env::temp_dir().join(format!(
            "lv-log-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut log = Rolling::new(dir.clone(), 4, 2).unwrap();
        for line in [b"1111", b"2222", b"3333", b"4444"] {
            log.append(line).unwrap();
        }
        drop(log);
        let mut log = Rolling::new(dir.clone(), 4, 2).unwrap();
        log.append(b"5").unwrap();
        for (index, expected) in ["5", "4444", "3333"].iter().enumerate() {
            assert_eq!(fs::read_to_string(log.path(index)).unwrap(), *expected);
        }
        assert!(!log.path(3).exists());
        drop(log);
        fs::remove_dir_all(dir).unwrap();
    }
}

// Never persist arbitrary vendor text. Only report known operations and values.
fn parse_device(line: &[u8]) -> Option<(&'static str, i32)> {
    const OPS: &[&str] = &[
        "LoadLibrary",
        "Startup_V4",
        "SycVoiceTalkStart",
        "SycVoiceTalkInputData",
        "SycVoiceTalkStop",
        "SyncLogon",
        "SyncRealPlay",
        "CapturePicData",
        "InvalidJPEG",
        "DecodedJPEG",
        "FallbackJPEG",
        "StopRealPlay",
        "Logoff",
        "Cleanup",
    ];
    let text = String::from_utf8_lossy(line);
    if let Some((_, record)) = text.rsplit_once("LVSDK ") {
        let (name, value) = record.trim().split_once(' ')?;
        if let Some(missing) = name.strip_prefix("Missing_") {
            return OPS
                .iter()
                .position(|op| *op == missing)
                .map(|i| (OPS[i], -9999));
        }
        let op = OPS.iter().find(|op| **op == name)?;
        return Some((*op, value.parse().ok()?));
    }
    if text.contains("[ERR]") {
        for name in ["libavcodec.so", "libavutil.so", "libQAudioSDK.so"] {
            if text.contains(name) {
                return Some((name, -1));
            }
        }
        if let Some((_, tail)) = text.split_once("errno=") {
            let digits = tail.split(|c: char| !c.is_ascii_digit()).next()?;
            return Some(("socket_errno", digits.parse().ok()?));
        }
        return Some(("vendor_error", 0));
    }
    None
}

pub async fn device(attempt: u64, mut pipe: tokio::process::ChildStderr) {
    use tokio::io::AsyncReadExt;
    let mut buf = [0u8; 4096];
    let mut line = Vec::with_capacity(1024);
    let mut suppressed = 0u64;
    let mut seen = std::collections::HashSet::new();
    loop {
        let n = match pipe.read(&mut buf).await {
            Ok(n) => n,
            Err(error) => {
                tracing::warn!(attempt,%error,"device log pipe failed");
                break;
            }
        };
        if n == 0 {
            break;
        }
        for &byte in &buf[..n] {
            if byte != b'\n' {
                if line.len() < 4096 {
                    line.push(byte)
                }
                continue;
            }
            if let Some((operation, value)) = parse_device(&line) {
                if !seen.insert(operation)
                    && matches!(
                        operation,
                        "vendor_error"
                            | "socket_errno"
                            | "libQAudioSDK.so"
                            | "libavcodec.so"
                            | "libavutil.so"
                            | "CapturePicData"
                            | "InvalidJPEG"
                            | "DecodedJPEG"
                            | "FallbackJPEG"
                    )
                {
                    suppressed += 1;
                } else {
                    match operation {
                        "DecodedJPEG" | "FallbackJPEG" => {
                            tracing::debug!(target:"device",attempt,operation,bytes=value,"JPEG ready")
                        }
                        _ if value == -9999 => {
                            tracing::error!(target:"device",attempt,operation,"SDK export missing")
                        }
                        "InvalidJPEG" | "vendor_error" | "socket_errno" => {
                            tracing::warn!(target:"device",attempt,operation,value,"SDK diagnostic")
                        }
                        _ if value != 0 => {
                            tracing::warn!(target:"device",attempt,operation,code=value,"SDK diagnostic")
                        }
                        _ => {
                            tracing::info!(target:"device",attempt,operation,code=value,"SDK call")
                        }
                    }
                }
            }
            line.clear()
        }
    }
    if suppressed > 0 {
        tracing::debug!(attempt, suppressed, "repeated SDK diagnostics omitted")
    }
}

#[test]
fn vendor_diagnostics_are_allowlisted() {
    assert_eq!(
        parse_device(b"LVSDK SyncLogon -302"),
        Some(("SyncLogon", -302))
    );
    assert_eq!(parse_device(b"password=secret"), None);
    assert_eq!(parse_device(b"LVSDK SyncLogon 0 password=secret"), None);
    assert_eq!(
        parse_device(b"[ERR] user=secret,errno=111,ip=192.0.2.1"),
        Some(("socket_errno", 111))
    );
    assert_eq!(parse_device(b"LVSDK unknown 123"), None);
}
