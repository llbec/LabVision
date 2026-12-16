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
        version: env!("CARGO_PKG_VERSION"),
        uptime_seconds: start.elapsed().as_secs(),
        platform: std::env::consts::OS,
        arch: std::env::consts::ARCH,
    })
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt().with_ansi(false).init();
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
        .layer(axum::middleware::map_response(
            async |mut res: axum::response::Response| {
                res.headers_mut().insert(
                    header::CACHE_CONTROL,
                    header::HeaderValue::from_static("no-store"),
                );
                res
            },
        ))
        .with_state(Instant::now());
    let port = std::env::var("LAB_VISION_PORT")
        .unwrap_or_else(|_| "8787".into())
        .parse::<u16>()
        .map_err(|_| std::io::Error::other("Invalid LAB_VISION_PORT"))?;
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    tracing::info!("LabVision http://{}/", listener.local_addr()?);
    axum::serve(listener, app).await
}
