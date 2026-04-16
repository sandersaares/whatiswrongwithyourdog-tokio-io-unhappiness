//! Minimal repro: hyper HTTP/2 serve_connection on a futures LocalPool + tokio reactor.
//! Run the server first, then run repro-client in a separate terminal.

use std::time::Instant;

use futures::task::LocalSpawnExt;
use http_body_util::Full;
use hyper::body::Bytes;
use hyper::server::conn::http2;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};

const ADDR: &str = "127.0.0.1:50051";

fn info() -> String {
    let t = std::thread::current();
    #[cfg(windows)]
    let core = unsafe { windows_sys::Win32::System::Threading::GetCurrentProcessorNumber() };
    #[cfg(not(windows))]
    let core = unsafe { libc::sched_getcpu() };
    format!("[{:?} core {}]", t.id(), core)
}

static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

fn ts() -> String {
    let elapsed = START.get_or_init(Instant::now).elapsed();
    format!("{:>8.3}ms", elapsed.as_secs_f64() * 1000.0)
}

async fn hello(
    _req: Request<hyper::body::Incoming>,
) -> Result<Response<Full<Bytes>>, std::convert::Infallible> {
    Ok(Response::new(Full::new(Bytes::from("hello\n"))))
}

fn main() {
    START.get_or_init(Instant::now);
    eprintln!(
        "{} {} server starting (futures LocalPool + tokio reactor)",
        ts(),
        info()
    );

    let tokio_rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let _guard = tokio_rt.enter();

    let mut pool = futures::executor::LocalPool::new();
    let spawner = pool.spawner();

    pool.run_until(async move {
        let listener = tokio::net::TcpListener::bind(ADDR).await.unwrap();
        eprintln!("{} {} listening on {ADDR}", ts(), info());

        loop {
            let (stream, peer) = listener.accept().await.unwrap();
            eprintln!("{} {} accepted from {peer}", ts(), info());

            let io = TokioIo::new(stream);

            spawner
                .spawn_local(async move {
                    let result = http2::Builder::new(TokioExecutor::new())
                        .timer(TokioTimer::new())
                        .serve_connection(io, service_fn(hello))
                        .await;
                    eprintln!("{} {} connection done: {result:?}", ts(), info());
                })
                .unwrap();
        }
    });
}
