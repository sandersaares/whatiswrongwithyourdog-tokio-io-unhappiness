//! Client for HTTP/2 repro. Opens N concurrent HTTP/2 connections.

use std::thread;
use std::time::Duration;

use http_body_util::BodyExt;
use http_body_util::Full;
use hyper::body::Bytes;

const NUM_CONNECTIONS: usize = 2;
const URL: &str = "http://127.0.0.1:50051/";

#[tokio::main]
async fn main() {
    let client = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
        .http2_only(true)
        .build_http::<Full<Bytes>>();

    let start = std::time::Instant::now();

    let futs: Vec<_> = (0..NUM_CONNECTIONS)
        .map(|_| {
            let client = client.clone();
            async move {
                let resp = client.get(URL.parse().unwrap()).await.unwrap();
                _ = resp.into_body().collect().await.unwrap();
            }
        })
        .collect();

    _ = futures::future::join_all(futs).await;

    let total = start.elapsed();
    eprintln!("total time taken: {total:?}");

    if total > Duration::from_secs(1) {
        eprintln!("WARNING: total time exceeded 1 second");

        // Give user time no notice and press stop on debugger/profiler without generating more noise.
        thread::sleep(Duration::from_secs(10));
    }
}
