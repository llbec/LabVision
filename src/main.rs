// Cargo requires three numeric components. Display the roadmap revision as the fourth.
const VERSION: &str = concat!(
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR"),
    ".",
    env!("CARGO_PKG_VERSION_PATCH"),
    ".",
    env!("CARGO_PKG_VERSION_PRE")
);
mod camera;
mod detector;
mod logging;
mod media;
use axum::{Json, Router, extract::State, http::header, response::Html, routing::get};
use std::{net::Ipv4Addr, time::Instant};

#[derive(serde::Serialize)]
struct Health {
    status: &'static str,
    version: &'static str,
    uptime_seconds: u64,
    platform: &'static str,
    arch: &'static str,
}

async fn health(State(start): State<Instant>) -> Json<Health> {
    Json(Health {
        status: "ok",
        version: crate::VERSION,
        uptime_seconds: start.elapsed().as_secs(),
        platform: std::env::consts::OS,
        arch: std::env::consts::ARCH,
    })
}

fn main() -> std::io::Result<()> {
    let mode = std::env::args_os().nth(1);
    let check = mode.as_deref() == Some(std::ffi::OsStr::new("--check-ai"));
    let pose = mode.as_deref() == Some(std::ffi::OsStr::new("--detect-pose"));
    let hands = mode.as_deref() == Some(std::ffi::OsStr::new("--detect-hands"));
    if check || pose || hands || mode.as_deref() == Some(std::ffi::OsStr::new("--detect-person")) {
        let result = detector::worker(check, pose, hands);
        if let Err(e) = &result {
            eprintln!("AI_ERROR {e}");
        }
        // The macOS test dylib tears down a global mutex before its finalizer.
        // Session and pipes are already dropped and output flushed by worker().
        #[cfg(target_os = "macos")]
        unsafe {
            libc::_exit(i32::from(result.is_err()))
        }
        #[cfg(not(target_os = "macos"))]
        return result.map_err(|_| std::io::Error::other("local detector failed"));
    }
    server()
}

#[tokio::main]
async fn server() -> std::io::Result<()> {
    logging::init();
    let result = run().await;
    if let Err(e) = &result {
        tracing::error!(error=%e,"service failed");
    }
    result
}

async fn run() -> std::io::Result<()> {
    let app = Router::new()
        .route("/api/health", get(health))
        .route(
            "/",
            get(async || Html(include_str!("../web/dist/index.html"))),
        )
        .route(
            "/app.js",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_str!("../web/dist/app.js"),
                )
            }),
        )
        .route(
            "/app.css",
            get(async || {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("../web/dist/app.css"),
                )
            }),
        )
        .with_state(Instant::now())
        .merge(camera::routes())
        .layer(axum::middleware::from_fn(
            |req: axum::extract::Request, next: axum::middleware::Next| async move {
                // Only the local UI should be able to open a camera or read frames.
                let host = req
                    .headers()
                    .get(header::HOST)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .split(':')
                    .next();
                if !matches!(host, Some("127.0.0.1" | "localhost"))
                    || req
                        .headers()
                        .get("sec-fetch-site")
                        .is_some_and(|v| v == "cross-site")
                {
                    return axum::response::Response::builder()
                        .status(403)
                        .body(axum::body::Body::empty())
                        .unwrap();
                }
                next.run(req).await
            },
        ))
        .layer(axum::middleware::map_response(
            async |mut res: axum::response::Response| {
                res.headers_mut().insert(
                    header::CACHE_CONTROL,
                    header::HeaderValue::from_static("no-store"),
                );
                res
            },
        ));
    let port = std::env::var("LAB_VISION_PORT")
        .unwrap_or_else(|_| "8787".into())
        .parse::<u16>()
        .map_err(|_| std::io::Error::other("Invalid LAB_VISION_PORT"))?;
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    tracing::info!("LabVision http://{}/", listener.local_addr()?);
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
}
