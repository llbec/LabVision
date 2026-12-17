use super::*;
use std::time::Instant;
use tokio::process::{Child, ChildStdin, ChildStdout};

const MAX_AGE: Duration = Duration::from_secs(3);
#[derive(Default, Clone)]
pub(super) struct Analysis(Arc<Mutex<Option<Job>>>);
struct Job {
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
    inference_ms: Option<u32>,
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
            inference_ms: None,
            total_ms: None,
            captured: Instant::now(),
            session: None,
        }
    }
}
impl Analysis {
    pub(super) fn stop(&self) {
        if self.0.lock().unwrap().take().is_some() {
            tracing::info!("person detection stopped")
        }
    }
    pub(super) fn status(&self, s: &Snapshot) -> ResultView {
        let guard = self.0.lock().unwrap();
        let Some(job) = guard.as_ref() else {
            return ResultView::empty("off");
        };
        if job.task.is_finished() {
            return ResultView::empty("failed");
        }
        if s.status != "online" || s.captured.elapsed() > MAX_AGE {
            return ResultView::empty("waiting");
        }
        let result = job.result.lock().unwrap().clone();
        if let Some(tx) = &result.session
            && (result.captured.elapsed() > MAX_AGE
                || !s.commands.as_ref().is_some_and(|c| c.same_channel(tx)))
        {
            return ResultView::empty("waiting");
        }
        result
    }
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
    if guard.as_ref().is_some_and(|job| !job.task.is_finished()) {
        return Ok(StatusCode::OK);
    }
    let result = Arc::new(Mutex::new(ResultView::empty("loading")));
    let task = tokio::spawn(run(c.view.clone(), result.clone()));
    *guard = Some(Job { task, result });
    tracing::info!("person detection enabled model=yolo11n device=cpu");
    Ok(StatusCode::ACCEPTED)
}
pub(super) async fn stop(
    State(c): State<Camera>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    authorize(&headers)?;
    c.analysis.stop();
    Ok(StatusCode::OK)
}

struct Worker {
    _child: Child,
    input: ChildStdin,
    output: ChildStdout,
}
impl Worker {
    async fn open() -> Result<Self, &'static str> {
        let exe = std::env::current_exe().map_err(|_| "worker_error")?;
        let dir = exe.parent().unwrap().join("ai");
        if !dir.join("yolo11n.onnx").is_file() {
            return Err("missing_model");
        }
        if !dir.join(crate::detector::library()).is_file() {
            return Err("missing_runtime");
        }
        let mut child = Command::new(exe)
            .arg("--detect-person")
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
        if output.read_exact(&mut header).await.is_err() || &header != b"LV41" {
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
    async fn infer(&mut self, frame: &[u8]) -> std::io::Result<(u32, u32)> {
        self.input.write_u32_le(frame.len() as u32).await?;
        self.input.write_all(frame).await?;
        Ok((
            self.output.read_u32_le().await?,
            self.output.read_u32_le().await?,
        ))
    }
}

async fn run(view: View, result: Arc<Mutex<ResultView>>) {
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
                match timeout(Duration::from_secs(15), Worker::open())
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
            let started = Instant::now();
            let response = timeout(
                Duration::from_secs(5),
                worker.as_mut().unwrap().infer(&jpeg),
            )
            .await;
            match response {
                Ok(Ok((count, ms))) => {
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
                        inference_ms: Some(ms),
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
