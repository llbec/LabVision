mod analysis;
use analysis::vision;
use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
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
    sync::{mpsc, watch},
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
    #[serde(skip)]
    captured: std::time::Instant,
    whep: Option<String>,
    status: &'static str,
    talk: &'static str,
    #[serde(skip)]
    commands: Option<mpsc::Sender<u8>>,
    frame_id: u64,
    received_ms: u64,
    #[serde(skip)]
    jpeg: Option<Bytes>,
}
impl Snapshot {
    fn empty(status: &'static str) -> Self {
        Self {
            captured: std::time::Instant::now(),
            whep: None,
            status,
            talk: "idle",
            commands: None,
            frame_id: 0,
            received_ms: 0,
            jpeg: None,
        }
    }
}
type View = Arc<Mutex<Snapshot>>;
struct Request {
    packet: Vec<u8>,
    source: Option<String>,
}
#[derive(Clone)]
struct Camera {
    vision: vision::Vision,
    analysis: analysis::Analysis,
    desired: watch::Sender<Option<Arc<Request>>>,
    view: View,
}

pub fn routes() -> Router {
    let (desired, rx) = watch::channel(None);
    let view = Arc::new(Mutex::new(Snapshot::empty("idle")));
    tokio::spawn(supervise(rx, view.clone()));
    let analysis = analysis::Analysis::default();
    let vision = vision::Vision::new(&analysis);
    let camera = Camera {
        desired,
        view,
        analysis,
        vision,
    };
    tokio::spawn(vision::schedule(camera.clone()));
    Router::new()
        .merge(vision::routes().layer(axum::extract::DefaultBodyLimit::max(65536)))
        .route("/api/camera", get(status).post(connect).delete(disconnect))
        .route("/api/camera/talk", post(talk))
        .route("/api/camera/frame", get(frame))
        .route(
            "/api/analysis",
            post(analysis::start).delete(analysis::stop),
        )
        .route("/api/analysis/pose", post(analysis::pose))
        .route(
            "/api/analysis/yoloe",
            post(analysis::compare).layer(axum::extract::DefaultBodyLimit::max(8192)),
        )
        .route("/api/analysis/roi", axum::routing::put(analysis::region))
        .route("/api/analysis/frame/{id}", get(analysis::image))
        .with_state(camera)
        .layer(axum::extract::DefaultBodyLimit::max(2048))
}

// Browser mutations require a same-origin custom header. Never echo login JSON.
async fn connect(
    State(c): State<Camera>,
    headers: HeaderMap,
    body: Result<Json<Login>, axum::extract::rejection::JsonRejection>,
) -> Result<StatusCode, StatusCode> {
    authorize(&headers)?;
    let login = body.map_err(|_| {
        tracing::warn!("invalid camera request");
        StatusCode::BAD_REQUEST
    })?;
    let packet = login
        .encode()
        .inspect_err(|_| tracing::warn!("invalid camera parameters"))?;
    tracing::info!(
        port = login.port,
        channel = login.channel,
        "camera connect requested"
    );
    c.analysis.reset();
    c.vision.reset_scope();
    c.desired.send_replace(Some(Arc::new(Request {
        packet,
        source: (login.channel == 1)
            .then(|| crate::media::source(login.ip, &login.username, &login.password)),
    })));
    Ok(StatusCode::ACCEPTED)
}
fn authorize(headers: &HeaderMap) -> Result<(), StatusCode> {
    if headers.get("x-lab-vision").and_then(|v| v.to_str().ok()) == Some("camera") {
        Ok(())
    } else {
        Err(StatusCode::FORBIDDEN)
    }
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Target {
    Device,
    Channel,
}

async fn talk(
    State(c): State<Camera>,
    headers: HeaderMap,
    Json(target): Json<Target>,
) -> Result<StatusCode, StatusCode> {
    authorize(&headers)?;
    let mut view = c.view.lock().unwrap();
    if view.status != "online" || matches!(view.talk, "queued" | "sending") {
        return Err(StatusCode::CONFLICT);
    }
    let cmd = match target {
        Target::Device => b'D',
        Target::Channel => b'C',
    };
    view.commands
        .as_ref()
        .ok_or(StatusCode::CONFLICT)?
        .try_send(cmd)
        .map_err(|_| StatusCode::CONFLICT)?;
    view.talk = "queued";
    tracing::info!(target_mode=%char::from(cmd),rate_hz=8000,channels=1,bits=16,packet_ms=40,"manual talk requested");
    Ok(StatusCode::ACCEPTED)
}

fn audio_status(code: i32) -> &'static str {
    match code {
        -10 => "sending",
        -11 => "sent",
        -12 => "unsupported",
        -13 => "invalid_audio",
        -14 => "start_failed",
        -15 => "input_failed",
        -16 => "stop_failed",
        _ => "cancelled",
    }
}

async fn disconnect(State(c): State<Camera>, headers: HeaderMap) -> Result<StatusCode, StatusCode> {
    authorize(&headers)?;
    tracing::info!("camera disconnect requested");
    c.analysis.reset();
    c.vision.reset_scope();
    c.desired.send_replace(None);
    *c.view.lock().unwrap() = Snapshot::empty("idle");
    Ok(StatusCode::ACCEPTED)
}
#[derive(serde::Serialize)]
struct Status {
    #[serde(flatten)]
    camera: Snapshot,
    analysis: analysis::ResultView,
    gloves: vision::Report,
}
async fn status(State(c): State<Camera>) -> Json<Status> {
    let camera = c.view.lock().unwrap().clone();
    Json(Status {
        analysis: c.analysis.status(&camera),
        gloves: c.vision.report(&camera),
        camera,
    })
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

async fn supervise(mut rx: watch::Receiver<Option<Arc<Request>>>, view: View) {
    let dir = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join("device");
    let binary = dir.join(format!("lab-vision-device{}", std::env::consts::EXE_SUFFIX));
    let mut seq = 0;
    let mut attempt = 0u64;
    let mut delay = 2;
    loop {
        let request = rx.borrow_and_update().clone();
        let Some(request) = request else {
            *view.lock().unwrap() = Snapshot::empty("idle");
            if rx.changed().await.is_err() {
                return;
            }
            delay = 2;
            continue;
        };
        *view.lock().unwrap() = Snapshot::empty("connecting");
        attempt += 1;
        let started = std::time::Instant::now();
        let mut summary = started;
        let mut frames = 0u64;
        tracing::info!(attempt, "starting device worker");
        let mut cmd = Command::new(&binary);
        cmd.current_dir(&dir)
            .env_remove("LAB_VISION_API_KEY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(target_os = "linux")]
        cmd.env("LD_LIBRARY_PATH", &dir);
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(error) => {
                tracing::error!(attempt,%error,"device worker failed to start");
                *view.lock().unwrap() = Snapshot::empty("worker_missing");
                if rx.changed().await.is_err() {
                    return;
                }
                continue;
            }
        };
        tracing::debug!(attempt,pid=?child.id(),"device worker started");
        let mut diagnostics = tokio::spawn(crate::logging::device(
            attempt,
            child.stderr.take().unwrap(),
        ));
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        // A new queue per worker prevents replay across disconnect/reconnect.
        let (tx, mut commands) = mpsc::channel::<u8>(1);
        let mut deadline = Duration::from_secs(35);
        let mut reported = None;
        let mut stage = "connecting";
        let mut relay = crate::media::Relay::new();
        let changed = if input.write_all(&request.packet).await.is_ok() {
            'session: loop {
                // Preserve a partially read JPEG while writing a talk command.
                let pending = timeout(deadline, read_message(&mut output));
                tokio::pin!(pending);
                let msg = loop {
                    tokio::select! {
                        biased;
                        _=rx.changed()=>break 'session true,
                        Some(command)=commands.recv()=>{
                            if input.write_all(&[command]).await.is_err(){
                                break 'session false;
                            }
                        }
                        result=&mut pending=>break result,
                    }
                };
                match msg {
                    Ok(Ok(Message::Event(code @ -3..=-1))) => {
                        stage = match code {
                            -1 => "logging_in",
                            -2 => "starting_stream",
                            _ => "waiting_frame",
                        };
                        tracing::info!(
                            attempt,
                            stage,
                            elapsed_ms = started.elapsed().as_millis() as u64,
                            "camera progress"
                        );
                        *view.lock().unwrap() = Snapshot::empty(stage);
                    }
                    Ok(Ok(Message::Event(code @ -17..=-10))) => {
                        let status = audio_status(code);
                        tracing::info!(attempt, status, "talk state");
                        view.lock().unwrap().talk = status;
                    }
                    Ok(Ok(Message::Event(code))) => {
                        reported = Some(code);
                        break false;
                    }
                    Ok(Ok(Message::Frame(jpeg))) => {
                        stage = "online";
                        seq += 1;
                        frames += 1;
                        if frames == 1 {
                            tracing::info!(
                                attempt,
                                frame_id = seq,
                                bytes = jpeg.len(),
                                elapsed_ms = started.elapsed().as_millis() as u64,
                                "first JPEG received"
                            );
                        } else if summary.elapsed() >= Duration::from_secs(30) {
                            tracing::debug!(
                                attempt,
                                frames,
                                frame_id = seq,
                                bytes = jpeg.len(),
                                "preview active"
                            );
                            summary = std::time::Instant::now();
                        }
                        delay = 2;
                        deadline = Duration::from_secs(10);
                        let whep = request.source.as_deref().and_then(|url| relay.update(url));
                        let mut current = view.lock().unwrap();
                        *current = Snapshot {
                            captured: std::time::Instant::now(),
                            whep,
                            talk: current.talk,
                            commands: Some(tx.clone()),
                            status: "online",
                            frame_id: seq,
                            received_ms: SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_millis() as u64,
                            jpeg: Some(jpeg),
                        };
                    }
                    Ok(Err(error)) => {
                        tracing::warn!(attempt,stage,%error,"preview pipe closed");
                        break false;
                    }
                    Err(_) => {
                        tracing::warn!(
                            attempt,
                            stage,
                            timeout_s = deadline.as_secs(),
                            "worker timeout"
                        );
                        reported = Some(-403);
                        break false;
                    }
                }
            }
        } else {
            false
        };
        drop(relay);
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
                tracing::warn!(attempt, stage, "worker did not exit within grace period");
                let _ = child.kill().await;
                Some(-403)
            }
        };
        if timeout(Duration::from_millis(250), &mut diagnostics)
            .await
            .is_err()
        {
            diagnostics.abort();
        }
        tracing::info!(attempt,frames,exit=?code,elapsed_ms=started.elapsed().as_millis() as u64,"device worker stopped");
        if changed {
            delay = 2;
            continue;
        }
        let code = reported.or(code);
        let (reason, retry) = failure(code);
        tracing::warn!(
            attempt,
            stage,
            ?code,
            reason,
            retry,
            "camera connection ended"
        );
        *view.lock().unwrap() = Snapshot::empty(reason);
        if !retry {
            if rx.changed().await.is_err() {
                return;
            }
            delay = 2;
        } else {
            tracing::info!(attempt, delay_s = delay, "reconnect scheduled");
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
