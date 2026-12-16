use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
};
use std::{
    net::Ipv4Addr,
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::watch,
    time::{sleep, timeout},
};

#[derive(serde::Deserialize)]
struct Login {
    ip: Ipv4Addr,
    port: u16,
    username: String,
    password: String,
    channel: u8,
}

impl Login {
    fn encode(&self) -> Result<Vec<u8>, StatusCode> {
        let ip = self.ip.to_string();
        let mut packet = Vec::new();
        for field in [&ip, &self.username, &self.password] {
            if field.is_empty() || field.len() > 15 || field.contains('\0') {
                return Err(StatusCode::BAD_REQUEST);
            }
            packet.push(field.len() as u8);
            packet.extend(field.as_bytes());
        }
        if self.port == 0 || self.channel == 0 || self.username.trim().is_empty() {
            return Err(StatusCode::BAD_REQUEST);
        }
        packet.extend(self.port.to_le_bytes());
        packet.push(self.channel - 1);
        Ok(packet)
    }
}

#[derive(serde::Serialize, Clone)]
struct Snapshot {
    status: &'static str,
    frame_id: u64,
    received_ms: u64,
    #[serde(skip)]
    jpeg: Option<Bytes>,
}
impl Snapshot {
    fn empty(status: &'static str) -> Self {
        Self {
            status,
            frame_id: 0,
            received_ms: 0,
            jpeg: None,
        }
    }
}
type View = Arc<Mutex<Snapshot>>;
#[derive(Clone)]
struct Camera {
    desired: watch::Sender<Option<Arc<Vec<u8>>>>,
    view: View,
}

pub fn routes() -> Router {
    let (desired, rx) = watch::channel(None);
    let view = Arc::new(Mutex::new(Snapshot::empty("idle")));
    tokio::spawn(supervise(rx, view.clone()));
    Router::new()
        .route("/api/camera", get(status).post(connect).delete(disconnect))
        .route("/api/camera/frame", get(frame))
        .with_state(Camera { desired, view })
        .layer(axum::extract::DefaultBodyLimit::max(2048))
}

// Browser mutations require a same-origin custom header. Never echo login JSON.
async fn connect(
    State(c): State<Camera>,
    headers: HeaderMap,
    body: Result<Json<Login>, axum::extract::rejection::JsonRejection>,
) -> Result<StatusCode, StatusCode> {
    authorize(&headers)?;
    let packet = body.map_err(|_| StatusCode::BAD_REQUEST)?.encode()?;
    c.desired.send_replace(Some(Arc::new(packet)));
    Ok(StatusCode::ACCEPTED)
}
fn authorize(headers: &HeaderMap) -> Result<(), StatusCode> {
    if headers.get("x-lab-vision").and_then(|v| v.to_str().ok()) == Some("camera") {
        Ok(())
    } else {
        Err(StatusCode::FORBIDDEN)
    }
}
async fn disconnect(State(c): State<Camera>, headers: HeaderMap) -> Result<StatusCode, StatusCode> {
    authorize(&headers)?;
    c.desired.send_replace(None);
    *c.view.lock().unwrap() = Snapshot::empty("idle");
    Ok(StatusCode::ACCEPTED)
}
async fn status(State(c): State<Camera>) -> Json<Snapshot> {
    Json(c.view.lock().unwrap().clone())
}
async fn frame(State(c): State<Camera>) -> impl IntoResponse {
    let s = c.view.lock().unwrap().clone();
    match s.jpeg {
        Some(jpg) => (
            [
                ("content-type", "image/jpeg".to_owned()),
                ("x-frame-id", s.frame_id.to_string()),
                ("x-received-ms", s.received_ms.to_string()),
            ],
            jpg,
        )
            .into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    }
}

fn failure(code: Option<i32>) -> (&'static str, bool) {
    match code {
        Some(20) => ("sdk_error", false),
        Some(21) => ("auth_failed", false),
        Some(22) => ("locked", false),
        Some(23) => ("port_error", false),
        Some(-300) => ("login_timeout", true),
        Some(-301 | -302) => ("auth_failed", false),
        Some(-303) => ("locked", false),
        Some(-304) => ("network_error", true),
        Some(-305) => ("port_error", false),
        Some(-306) => ("login_failed", false),
        Some(-307) => ("stream_timeout", true),
        Some(-308) => ("stream_error", true),
        Some(-401) => ("decode_error", false),
        Some(-402 | 24) => ("frame_timeout", true),
        Some(-403) => ("worker_timeout", true),
        Some(25) => ("login_failed", false),
        Some(26) => ("stream_error", true),
        Some(27) => ("decode_error", false),
        _ => ("worker_error", true),
    }
}

enum Message {
    Event(i32),
    Frame(Bytes),
}

async fn read_message(r: &mut tokio::process::ChildStdout) -> std::io::Result<Message> {
    let prefix = r.read_i32_le().await?;
    if prefix < 0 {
        return Ok(Message::Event(prefix));
    }
    let size = prefix as usize;
    if !(4..=8 * 1024 * 1024).contains(&size) {
        return Err(std::io::Error::other("frame size"));
    }
    let mut data = vec![0; size];
    r.read_exact(&mut data).await?;
    if !data.starts_with(&[255, 216]) || !data.ends_with(&[255, 217]) {
        return Err(std::io::Error::other("jpeg"));
    }
    Ok(Message::Frame(data.into()))
}

async fn supervise(mut rx: watch::Receiver<Option<Arc<Vec<u8>>>>, view: View) {
    let dir = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join("device");
    let binary = dir.join(format!("lab-vision-device{}", std::env::consts::EXE_SUFFIX));
    let mut seq = 0;
    let mut delay = 2;
    loop {
        let request = rx.borrow_and_update().clone();
        let Some(packet) = request else {
            *view.lock().unwrap() = Snapshot::empty("idle");
            if rx.changed().await.is_err() {
                return;
            }
            delay = 2;
            continue;
        };
        *view.lock().unwrap() = Snapshot::empty("connecting");
        let mut cmd = Command::new(&binary);
        cmd.current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(target_os = "linux")]
        cmd.env("LD_LIBRARY_PATH", &dir);
        let Ok(mut child) = cmd.spawn() else {
            *view.lock().unwrap() = Snapshot::empty("worker_missing");
            if rx.changed().await.is_err() {
                return;
            }
            continue;
        };
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let mut deadline = Duration::from_secs(35);
        let mut reported = None;
        let mut stage = "connecting";
        let changed = if input.write_all(&packet).await.is_ok() {
            loop {
                let msg = tokio::select! {
                    biased;
                    _=rx.changed()=>break true,
                    result=timeout(deadline, read_message(&mut output))=>result,
                };
                match msg {
                    Ok(Ok(Message::Event(code @ -3..=-1))) => {
                        stage = match code {
                            -1 => "logging_in",
                            -2 => "starting_stream",
                            _ => "waiting_frame",
                        };
                        *view.lock().unwrap() = Snapshot::empty(stage);
                    }
                    Ok(Ok(Message::Event(code))) => {
                        reported = Some(code);
                        break false;
                    }
                    Ok(Ok(Message::Frame(jpeg))) => {
                        stage = "online";
                        seq += 1;
                        delay = 2;
                        deadline = Duration::from_secs(10);
                        *view.lock().unwrap() = Snapshot {
                            status: "online",
                            frame_id: seq,
                            received_ms: SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_millis() as u64,
                            jpeg: Some(jpeg),
                        };
                    }
                    Ok(Err(_)) => break false,
                    Err(_) => {
                        reported = Some(-403);
                        break false;
                    }
                }
            }
        } else {
            false
        };
        drop(output);
        drop(input);
        *view.lock().unwrap() = Snapshot::empty(if changed {
            "stopping"
        } else {
            reported.map(|c| failure(Some(c)).0).unwrap_or("checking")
        });
        let code = match timeout(Duration::from_secs(2), child.wait()).await {
            Ok(Ok(exit)) => exit.code(),
            _ => {
                let _ = child.kill().await;
                Some(-403)
            }
        };
        if changed {
            delay = 2;
            continue;
        }
        let code = reported.or(code);
        let (reason, retry) = failure(code);
        tracing::warn!(stage, ?code, reason, retry, "camera connection ended");
        *view.lock().unwrap() = Snapshot::empty(reason);
        if !retry {
            if rx.changed().await.is_err() {
                return;
            }
            delay = 2;
        } else {
            tokio::select! {
                _=sleep(Duration::from_secs(delay))=>delay=(delay*2).min(30),
                _=rx.changed()=>delay=2
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn login_contract() {
        let mut c = Login {
            ip: Ipv4Addr::LOCALHOST,
            port: 3000,
            username: "a".into(),
            password: "b".into(),
            channel: 1,
        };
        assert_eq!(c.encode().unwrap(), b"\x09127.0.0.1\x01a\x01b\xb8\x0b\0");
        c.channel = 0;
        assert!(c.encode().is_err());
        c.channel = 1;
        c.password = "x".repeat(16);
        assert!(c.encode().is_err());
    }
    #[test]
    fn credentials_never_retry() {
        for code in [21, 22, 23, 25, -301, -302, -303, -305, -306] {
            assert!(!failure(Some(code)).1)
        }
        assert_eq!(failure(Some(-304)), ("network_error", true));
        assert_eq!(failure(Some(-300)), ("login_timeout", true));
        assert_eq!(failure(Some(-307)), ("stream_timeout", true));
        assert_eq!(failure(Some(-402)), ("frame_timeout", true));
        assert!(failure(None).1);
    }
}
