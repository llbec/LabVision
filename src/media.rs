use std::{
    env,
    hash::{BuildHasher, RandomState},
    io,
    net::{Ipv4Addr, TcpListener, UdpSocket},
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::process::{Child, Command};

fn escape(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char)
        } else {
            out.push_str(&format!("%{b:02X}"))
        }
    }
    out
}

pub fn source(ip: Ipv4Addr, user: &str, password: &str) -> String {
    format!("rtsp://{}:{}@{ip}:554", escape(user), escape(password))
}

// Lives for one authenticated SDK worker. The RTSP client is on-demand.
pub struct Relay {
    running: Option<(Child, String)>,
    retry: Instant,
}
impl Relay {
    pub fn new() -> Self {
        Self {
            running: None,
            retry: Instant::now(),
        }
    }
    pub fn update(&mut self, source: &str) -> Option<String> {
        if let Some((child, url)) = &mut self.running {
            if matches!(child.try_wait(), Ok(None)) {
                return Some(url.clone());
            }
            tracing::warn!("media relay exited, falling back to JPEG");
            self.running = None;
        }
        if Instant::now() >= self.retry {
            self.retry = Instant::now() + Duration::from_secs(10);
            match launch(source) {
                Ok((child, url)) => {
                    tracing::info!(pid=?child.id(),"media relay started");
                    self.running = Some((child, url.clone()));
                    return Some(url);
                }
                Err(error) => tracing::warn!(%error,"media relay unavailable, using JPEG"),
            }
        }
        None
    }
}

fn launch(source: &str) -> io::Result<(Child, String)> {
    let dir = env::current_exe()?.parent().unwrap().join("media");
    let http = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?;
    let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?;
    let port = env::var("LAB_VISION_PORT")
        .unwrap_or_else(|_| "8787".into())
        .parse::<u16>()
        .map_err(io::Error::other)?;
    let path = format!(
        "cam{:016x}{:016x}",
        RandomState::new().hash_one(0),
        RandomState::new().hash_one(1)
    );
    let mut cmd = Command::new(dir.join(format!("mediamtx{}", env::consts::EXE_SUFFIX)));
    for (key, _) in env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("MTX_")
        {
            cmd.env_remove(key);
        }
    }
    // No camera credentials on disk, in command lines, in browser responses or logs.
    let mut child = cmd
        .current_dir(dir)
        .arg("lab.yml")
        .env_remove("LAB_VISION_API_KEY")
        .env("MTX_WEBRTCADDRESS", http.to_string())
        .env("MTX_WEBRTCLOCALUDPADDRESS", udp.to_string())
        .env(
            "MTX_WEBRTCALLOWORIGINS",
            format!("http://127.0.0.1:{port},http://localhost:{port}"),
        )
        .env(
            format!("MTX_PATHS_{}_SOURCE", path.to_ascii_uppercase()),
            source,
        )
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = child.stdout.take().unwrap();
    tokio::spawn(async move {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            // Vendor diagnostics can contain source URLs. Only emit fixed categories.
            if line.contains(" ERR ") || line.starts_with("ERR:") {
                let reason = if line.contains("401") {
                    "authentication"
                } else if line.contains("timeout") {
                    "timeout"
                } else if line.contains("bind:") {
                    "bind"
                } else if line.contains("codec") {
                    "codec"
                } else {
                    "relay"
                };
                tracing::warn!(reason, "media stream error");
            } else if line.contains("peer connection established") {
                tracing::info!("WebRTC connected");
            } else if line.contains("peer connection closed") {
                tracing::info!("WebRTC disconnected");
            }
        }
    });
    Ok((child, format!("http://{http}/{path}/whep")))
}

#[test]
fn credentials_are_url_components() {
    assert_eq!(
        source(Ipv4Addr::LOCALHOST, "a@b", "%:/?# 中文"),
        "rtsp://a%40b:%25%3A%2F%3F%23%20%E4%B8%AD%E6%96%87@127.0.0.1:554"
    );
}
