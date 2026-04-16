//! Client for HTTP/2 repro. Opens N concurrent HTTP/2 connections.

use http_body_util::BodyExt;
use http_body_util::Full;
use hyper::body::Bytes;

const NUM_CONNECTIONS: usize = 5;
const URL: &str = "http://127.0.0.1:50051/";

fn info() -> String {
    let t = std::thread::current();
    #[cfg(windows)]
    let core = unsafe { windows_sys::Win32::System::Threading::GetCurrentProcessorNumber() };
    #[cfg(not(windows))]
    let core = unsafe { libc::sched_getcpu() };
    format!(
        "[thread {:?} {:?}, core {}]",
        t.id(),
        t.name().unwrap_or("?"),
        core
    )
}

#[tokio::main]
async fn main() {
    eprintln!(
        "{} client starting ({NUM_CONNECTIONS} connections)",
        info()
    );

    let client = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
        .http2_only(true)
        .build_http::<Full<Bytes>>();

    let start = std::time::Instant::now();
    eprintln!(
        "{} sending {NUM_CONNECTIONS} requests concurrently...",
        info()
    );

    let futs: Vec<_> = (0..NUM_CONNECTIONS)
        .map(|i| {
            let client = client.clone();
            let req_start = std::time::Instant::now();
            async move {
                let resp = client.get(URL.parse().unwrap()).await.unwrap();
                let body = resp.into_body().collect().await.unwrap().to_bytes();
                (
                    i,
                    String::from_utf8_lossy(&body).to_string(),
                    req_start.elapsed(),
                )
            }
        })
        .collect();

    let results = futures::future::join_all(futs).await;

    let total = start.elapsed();
    for (i, body, per_req) in &results {
        eprintln!(
            "{} response {i}: {:?} (individual: {per_req:?})",
            info(),
            body.trim()
        );
    }
    eprintln!("{} total: {total:?}", info());
}
