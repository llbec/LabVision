pub(super) mod vision;
use super::*;
use crate::detector::hands;
use crate::detector::{Predictions, Roi};
use std::time::Instant;
use tokio::process::{Child, ChildStdin, ChildStdout};

const MAX_AGE: Duration = Duration::from_secs(3);
#[derive(Default, Clone)]
pub(super) struct Analysis(Arc<Mutex<Control>>);
#[derive(Default)]
struct Control {
    job: Option<Job>,
    region: Arc<Mutex<Region>>,
}
#[derive(Default, Copy, Clone)]
struct Region {
    threshold: u8,
    roi: Roi,
    revision: u64,
}

struct Job {
    hands: Arc<tokio::sync::Mutex<Option<Worker>>>,
    pose: Arc<tokio::sync::Mutex<Option<Worker>>>,
    task: tokio::task::JoinHandle<()>,
    result: Arc<Mutex<ResultView>>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.task.abort();
    }
}
#[derive(Clone, serde::Serialize)]
pub(super) struct ResultView {
    pub state: &'static str,
    count: Option<u32>,
    frame_id: Option<u64>,
    received_ms: u64,
    #[serde(flatten)]
    predictions: Option<Predictions>,
    roi: Roi,
    #[serde(skip)]
    revision: u64,
    #[serde(skip)]
    jpeg: Option<Bytes>,
    total_ms: Option<u64>,
    #[serde(skip)]
    captured: Instant,
    #[serde(skip)]
    session: Option<mpsc::Sender<u8>>,
}
impl ResultView {
    fn empty(state: &'static str) -> Self {
        Self {
            state,
            count: None,
            frame_id: None,
            received_ms: 0,
            predictions: None,
            roi: Roi::default(),
            revision: 0,
            jpeg: None,
            total_ms: None,
            captured: Instant::now(),
            session: None,
        }
    }
}
impl Analysis {
    pub(super) fn stop(&self) {
        if self.0.lock().unwrap().job.take().is_some() {
            tracing::info!("person detection stopped")
        }
    }
    pub(super) fn reset(&self) {
        let mut c = self.0.lock().unwrap();
        let threshold = c.region.lock().unwrap().threshold;
        *c = Control::default();
        c.region.lock().unwrap().threshold = threshold;
    }
    pub(super) fn threshold(&self, n: u8) {
        let control = self.0.lock().unwrap();
        let mut region = control.region.lock().unwrap();
        if region.threshold != n {
            region.threshold = n;
            region.revision += 1;
        }
    }
    pub(super) fn status(&self, s: &Snapshot) -> ResultView {
        let control = self.0.lock().unwrap();
        let region = *control.region.lock().unwrap();
        let empty = |state| ResultView {
            roi: region.roi,
            ..ResultView::empty(state)
        };
        let Some(job) = &control.job else {
            return empty("off");
        };
        if job.task.is_finished() {
            return empty("failed");
        }
        if s.status != "online" || s.captured.elapsed() > MAX_AGE {
            return empty("waiting");
        }
        let mut r = job.result.lock().unwrap().clone();
        if let Some(tx) = &r.session
            && (r.revision != region.revision
                || r.captured.elapsed() > MAX_AGE
                || !s.commands.as_ref().is_some_and(|c| c.same_channel(tx)))
        {
            return empty("waiting");
        }
        r.roi = region.roi;
        r
    }
}
pub(super) async fn region(
    State(c): State<Camera>,
    headers: HeaderMap,
    Json(roi): Json<Roi>,
) -> Result<StatusCode, StatusCode> {
    authorize(&headers)?;
    if !roi.valid() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let control = c.analysis.0.lock().unwrap();
    if c.view.lock().unwrap().status != "online" {
        return Err(StatusCode::CONFLICT);
    }
    let mut active = control.region.lock().unwrap();
    if active.roi != roi {
        active.roi = roi;
        active.revision += 1;
        tracing::info!(?roi, "detection region updated");
        drop(active);
        drop(control);
        c.vision.reset_scope();
    }
    Ok(StatusCode::OK)
}
pub(super) async fn image(
    State(c): State<Camera>,
    axum::extract::Path(id): axum::extract::Path<u64>,
) -> impl IntoResponse {
    let snap = c.view.lock().unwrap().clone();
    let result = c.analysis.status(&snap);
    if result.frame_id == Some(id)
        && let Some(bytes) = result.jpeg
    {
        return ([("content-type", "image/jpeg")], bytes).into_response();
    }
    StatusCode::NOT_FOUND.into_response()
}
pub(super) async fn start(
    State(c): State<Camera>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    authorize(&headers)?;
    let mut guard = c.analysis.0.lock().unwrap();
    if c.view.lock().unwrap().status != "online" {
        return Err(StatusCode::CONFLICT);
    }
    if guard
        .job
        .as_ref()
        .is_some_and(|job| !job.task.is_finished())
    {
        return Ok(StatusCode::OK);
    }
    let result = Arc::new(Mutex::new(ResultView::empty("loading")));
    let task = tokio::spawn(run(c.view.clone(), result.clone(), guard.region.clone()));
    guard.job = Some(Job {
        task,
        result,
        hands: Default::default(),
        pose: Default::default(),
    });
    tracing::info!("person detection enabled model=yolo11n device=cpu");
    Ok(StatusCode::ACCEPTED)
}
pub(super) async fn stop(
    State(c): State<Camera>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    authorize(&headers)?;
    c.analysis.stop();
    c.vision.clear();
    Ok(StatusCode::OK)
}

// Keep Pose optional and independent from the worker used for alerts.
// Taking the worker out of the slot also discards a half-read pipe on cancellation.
pub(super) async fn pose(
    State(c): State<Camera>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    authorize(&headers)?;
    inspect(c, None).await
}

pub(super) async fn compare(
    State(c): State<Camera>,
    headers: HeaderMap,
    Json(prompts): Json<hands::Prompts>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    authorize(&headers)?;
    prompts.decode().ok_or(StatusCode::BAD_REQUEST)?;
    inspect(c, Some(prompts)).await
}

async fn inspect(
    c: Camera,
    prompts: Option<hands::Prompts>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let (slot, hand_slot) = {
        let control = c.analysis.0.lock().unwrap();
        let job = control.job.as_ref().ok_or(StatusCode::CONFLICT)?;
        (job.pose.clone(), job.hands.clone())
    };
    // Load before taking the frame so a cold start cannot make the first result stale.
    let mut extra = if let Some(prompts) = prompts {
        let mut lock = hand_slot
            .try_lock()
            .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
        if lock.is_none() {
            *lock = Some(
                timeout(Duration::from_secs(15), Worker::open("hands"))
                    .await
                    .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
                    .map_err(|state| {
                        tracing::warn!(state, "YOLOE initialization failed");
                        if state == "missing_model" {
                            StatusCode::FAILED_DEPENDENCY
                        } else {
                            StatusCode::SERVICE_UNAVAILABLE
                        }
                    })?,
            );
        }
        Some((lock, prompts))
    } else {
        None
    };
    let mut guard = slot.try_lock().map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let mut worker = match guard.take() {
        Some(w) => w,
        None => timeout(Duration::from_secs(15), Worker::open("pose"))
            .await
            .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
            .map_err(|state| {
                tracing::warn!(state, "pose initialization failed");
                if state == "missing_model" {
                    StatusCode::NOT_FOUND
                } else {
                    StatusCode::SERVICE_UNAVAILABLE
                }
            })?,
    };
    let snap = c.view.lock().unwrap().clone();
    let frame = c.analysis.status(&snap);
    let threshold = c
        .analysis
        .0
        .lock()
        .unwrap()
        .region
        .lock()
        .unwrap()
        .threshold;
    let (Some(jpeg), Some(predictions)) = (&frame.jpeg, &frame.predictions) else {
        *guard = Some(worker);
        return Err(StatusCode::CONFLICT);
    };
    let mut output = timeout(
        Duration::from_secs(5),
        worker.infer::<crate::detector::pose::Poses>(jpeg, frame.roi, threshold),
    )
    .await
    .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
    .map_err(|e| {
        tracing::warn!(error=%e,"pose inference failed");
        StatusCode::BAD_GATEWAY
    })?;
    *guard = Some(worker);
    drop(guard);
    output.associate(&predictions.persons);
    let mut local = serde_json::Value::Null;
    if let Some((lock, prompts)) = extra.take() {
        let mut lock = lock;
        let crops: Vec<_> = output
            .bodies
            .iter()
            .flat_map(|b| b.arms.iter().filter_map(|a| a.crop))
            .take(12)
            .collect();
        if !crops.is_empty() {
            let mut worker = lock.take().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
            let req = hands::Request {
                crops,
                prompts,
                roi: frame.roi,
            };
            local = timeout(Duration::from_secs(5), worker.classify(jpeg, &req))
                .await
                .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
                .map_err(|e| {
                    tracing::warn!(error=%e,"YOLOE inference failed");
                    StatusCode::BAD_GATEWAY
                })?;
            *lock = Some(worker);
        }
    }
    let current = c.view.lock().unwrap().clone();
    let latest = c.analysis.status(&current);
    let same_job = c
        .analysis
        .0
        .lock()
        .unwrap()
        .job
        .as_ref()
        .is_some_and(|job| Arc::ptr_eq(&slot, &job.pose));
    if !same_job
        || frame.captured.elapsed() > MAX_AGE
        || latest.state != "running"
        || latest.revision != frame.revision
        || !frame
            .session
            .as_ref()
            .zip(current.commands.as_ref())
            .is_some_and(|(a, b)| a.same_channel(b))
    {
        return Err(StatusCode::CONFLICT);
    }
    Ok(Json(
        serde_json::json!({"frame":frame,"pose":output,"local":local,"jpeg":STANDARD.encode(jpeg)}),
    ))
}

struct Worker {
    _child: Child,
    input: ChildStdin,
    output: ChildStdout,
}
impl Worker {
    async fn open(kind: &str) -> Result<Self, &'static str> {
        let exe = std::env::current_exe().map_err(|_| "worker_error")?;
        let dir = exe.parent().unwrap().join("ai");
        let (file, arg) = match kind {
            "hands" => (hands::MODEL, "--detect-hands"),
            "pose" => ("yolo11n-pose.onnx", "--detect-pose"),
            _ => ("yolo11n.onnx", "--detect-person"),
        };
        if !dir.join(file).is_file() {
            return Err("missing_model");
        }
        if !dir.join(crate::detector::library()).is_file() {
            return Err("missing_runtime");
        }
        let mut child = Command::new(exe)
            .arg(arg)
            .env_remove("LAB_VISION_API_KEY")
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| "worker_error")?;
        let mut stderr = child.stderr.take().unwrap();
        let diagnostics = tokio::spawn(async move {
            let mut bytes = Vec::new();
            let _ = (&mut stderr).take(8192).read_to_end(&mut bytes).await;
            let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
            String::from_utf8_lossy(&bytes).into_owned()
        });
        let input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let mut header = [0; 4];
        if output.read_exact(&mut header).await.is_err() || &header != b"LV43" {
            let exit = timeout(Duration::from_secs(1), child.wait())
                .await
                .ok()
                .and_then(Result::ok)
                .and_then(|s| s.code())
                .map(|c| format!("0x{:08X}", c as u32));
            let msg = timeout(Duration::from_secs(1), diagnostics)
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default();
            let (state, detail) = diagnose(&msg);
            tracing::warn!(state,?exit,%detail,"detector startup failed");
            return Err(state);
        }
        tracing::info!(pid=?child.id(),"local detector ready");
        Ok(Self {
            _child: child,
            input,
            output,
        })
    }
    async fn infer<T: serde::de::DeserializeOwned>(
        &mut self,
        frame: &[u8],
        roi: Roi,
        threshold: u8,
    ) -> std::io::Result<T> {
        self.input.write_u32_le(frame.len() as u32).await?;
        for n in roi.0 {
            self.input.write_u16_le(n).await?;
        }
        self.input.write_u8(threshold).await?;
        self.input.write_all(frame).await?;
        self.read_result().await
    }
    async fn classify(
        &mut self,
        jpeg: &[u8],
        req: &hands::Request,
    ) -> std::io::Result<serde_json::Value> {
        let data = serde_json::to_vec(req)?;
        self.input.write_u32_le(jpeg.len() as u32).await?;
        self.input.write_u32_le(data.len() as u32).await?;
        self.input.write_all(&data).await?;
        self.input.write_all(jpeg).await?;
        self.read_result().await
    }
    async fn read_result<T: serde::de::DeserializeOwned>(&mut self) -> std::io::Result<T> {
        let len = self.output.read_u32_le().await? as usize;
        if !(1..=1024 * 1024).contains(&len) {
            return Err(std::io::Error::other("invalid prediction size"));
        }
        let mut buf = vec![0; len];
        self.output.read_exact(&mut buf).await?;
        Ok(serde_json::from_slice(&buf)?)
    }
}

async fn run(view: View, result: Arc<Mutex<ResultView>>, region: Arc<Mutex<Region>>) {
    let mut worker = None;
    let mut last = 0;
    let mut summary = Instant::now();
    let mut samples = 0;
    loop {
        let frame = view.lock().unwrap().clone();
        if let Some(jpeg) = frame.jpeg
            && frame.captured.elapsed() < MAX_AGE
            && last != frame.frame_id
        {
            if worker.is_none() {
                *result.lock().unwrap() = ResultView::empty("loading");
                match timeout(Duration::from_secs(15), Worker::open("person"))
                    .await
                    .unwrap_or(Err("timeout"))
                {
                    Ok(w) => {
                        worker = Some(w);
                        continue;
                    }
                    Err(state) => {
                        tracing::warn!(state, "detector initialization failed");
                        *result.lock().unwrap() = ResultView::empty(state);
                        sleep(Duration::from_secs(10)).await;
                        continue;
                    }
                }
            }
            last = frame.frame_id;
            let active = *region.lock().unwrap();
            let started = Instant::now();
            let response = timeout(
                Duration::from_secs(5),
                worker
                    .as_mut()
                    .unwrap()
                    .infer::<Predictions>(&jpeg, active.roi, active.threshold),
            )
            .await;
            match response {
                Ok(Ok(predictions)) => {
                    let count = predictions.persons.len() as u32;
                    let ms = predictions.inference_ms;
                    let total = started.elapsed().as_millis() as u64;
                    samples += 1;
                    if samples == 1 || summary.elapsed() >= Duration::from_secs(30) {
                        tracing::info!(
                            samples,
                            frame_id = last,
                            count,
                            inference_ms = ms,
                            total_ms = total,
                            "person detection"
                        );
                        summary = Instant::now();
                    }
                    *result.lock().unwrap() = ResultView {
                        state: "running",
                        count: Some(count),
                        frame_id: Some(last),
                        received_ms: frame.received_ms,
                        predictions: Some(predictions),
                        roi: active.roi,
                        revision: active.revision,
                        jpeg: Some(jpeg),
                        total_ms: Some(total),
                        captured: frame.captured,
                        session: frame.commands,
                    };
                }
                err => {
                    worker = None;
                    let state = if err.is_err() {
                        "timeout"
                    } else {
                        "inference_error"
                    };
                    tracing::warn!(state, "detector restarting");
                    *result.lock().unwrap() = ResultView::empty(state);
                    sleep(Duration::from_secs(3)).await;
                    continue;
                }
            }
            sleep(Duration::from_millis(500).saturating_sub(started.elapsed())).await;
        } else {
            sleep(Duration::from_millis(100)).await
        }
    }
}

fn diagnose(msg: &str) -> (&'static str, String) {
    let detail = msg
        .lines()
        .find_map(|s| s.strip_prefix("AI_ERROR "))
        .unwrap_or(msg.trim());
    let state = match detail.split_whitespace().next() {
        Some("vc_runtime") => "vc_runtime",
        Some("runtime_load" | "runtime_init" | "session_init") => "runtime_error",
        Some("model_read" | "model_load") => "model_error",
        _ if detail.contains("ONNX Runtime binary") => "runtime_error",
        _ => "load_error",
    };
    (
        state,
        detail
            .chars()
            .filter(|c| !c.is_control())
            .take(512)
            .collect(),
    )
}
#[test]
fn startup_diagnostics() {
    assert_eq!(
        diagnose("AI_ERROR vc_runtime dll=MSVCP140.dll win32=Some(126)").0,
        "vc_runtime"
    );
    assert_eq!(
        diagnose("warning\nAI_ERROR model_load bytes=12 invalid").0,
        "model_error"
    );
    assert_eq!(diagnose("AI_ERROR runtime_init error").0, "runtime_error");
    assert_eq!(diagnose("").0, "load_error");
}
