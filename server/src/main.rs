//! Minimal repro: hyper HTTP/2 serve_connection on a debug executor + tokio reactor.
//! The debug executor logs every poll, wake, park, and unpark with timestamps.
//! Run the server first, then run repro-client in a separate terminal.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
use std::time::Instant;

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

// ---------------------------------------------------------------------------
// Debug Executor
// ---------------------------------------------------------------------------

static TASK_ID_COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TaskWakeState {
    woken: AtomicBool,
    task_id: usize,
    /// Signal the executor's parker when a task is woken from another thread.
    unparker: Arc<std::thread::Thread>,
}

fn make_waker(state: Arc<TaskWakeState>) -> Waker {
    let ptr = Arc::into_raw(state) as *const ();
    unsafe { Waker::from_raw(RawWaker::new(ptr, &DEBUG_WAKER_VTABLE)) }
}

static DEBUG_WAKER_VTABLE: RawWakerVTable = RawWakerVTable::new(
    debug_waker_clone,
    debug_waker_wake,
    debug_waker_wake_by_ref,
    debug_waker_drop,
);

unsafe fn debug_waker_clone(ptr: *const ()) -> RawWaker {
    let state = Arc::from_raw(ptr as *const TaskWakeState);
    let cloned = state.clone();
    std::mem::forget(state); // don't decrement ref count
    RawWaker::new(Arc::into_raw(cloned) as *const (), &DEBUG_WAKER_VTABLE)
}

unsafe fn debug_waker_wake(ptr: *const ()) {
    let state = Arc::from_raw(ptr as *const TaskWakeState);
    eprintln!(
        "{} {} WAKE task {} (wake, consumes waker)",
        ts(),
        info(),
        state.task_id
    );
    state.woken.store(true, Ordering::Release);
    state.unparker.unpark();
    // Arc dropped here — ref count decremented
}

unsafe fn debug_waker_wake_by_ref(ptr: *const ()) {
    let state = &*(ptr as *const TaskWakeState);
    eprintln!(
        "{} {} WAKE task {} (wake_by_ref)",
        ts(),
        info(),
        state.task_id
    );
    state.woken.store(true, Ordering::Release);
    state.unparker.unpark();
}

unsafe fn debug_waker_drop(ptr: *const ()) {
    let _ = Arc::from_raw(ptr as *const TaskWakeState);
}

struct DebugTask {
    id: usize,
    future: Pin<Box<dyn Future<Output = ()>>>,
    wake_state: Arc<TaskWakeState>,
    completed: bool,
}

struct DebugExecutor {
    tasks: RefCell<Vec<DebugTask>>,
    spawn_queue: Arc<Mutex<VecDeque<Pin<Box<dyn Future<Output = ()>>>>>>,
}

impl DebugExecutor {
    fn new() -> Self {
        Self {
            tasks: RefCell::new(Vec::new()),
            spawn_queue: Arc::new(Mutex::new(VecDeque::new())),
        }
    }

    fn spawner(&self) -> DebugSpawner {
        DebugSpawner {
            queue: self.spawn_queue.clone(),
            unparker: Arc::new(std::thread::current()),
        }
    }

    fn run<F: Future<Output = ()> + 'static>(&self, main_future: F) {
        // Add the main future as task 0
        let main_id = TASK_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
        let wake_state = Arc::new(TaskWakeState {
            woken: AtomicBool::new(true), // start as woken so it gets polled
            task_id: main_id,
            unparker: Arc::new(std::thread::current()),
        });
        self.tasks.borrow_mut().push(DebugTask {
            id: main_id,
            future: Box::pin(main_future),
            wake_state,
            completed: false,
        });

        loop {
            // Accept spawned tasks
            {
                let mut queue = self.spawn_queue.lock().unwrap();
                while let Some(fut) = queue.pop_front() {
                    let id = TASK_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
                    let wake_state = Arc::new(TaskWakeState {
                        woken: AtomicBool::new(true),
                        task_id: id,
                        unparker: Arc::new(std::thread::current()),
                    });
                    eprintln!("{} {} SPAWN task {id}", ts(), info());
                    self.tasks.borrow_mut().push(DebugTask {
                        id,
                        future: fut,
                        wake_state,
                        completed: false,
                    });
                }
            }

            let mut any_polled = false;
            let mut all_done = true;

            let task_count = self.tasks.borrow().len();
            for i in 0..task_count {
                let mut tasks = self.tasks.borrow_mut();
                let task = &mut tasks[i];

                if task.completed {
                    continue;
                }
                all_done = false;

                if !task.wake_state.woken.swap(false, Ordering::Acquire) {
                    continue;
                }

                any_polled = true;
                let id = task.id;
                let waker = make_waker(task.wake_state.clone());
                let mut cx = Context::from_waker(&waker);

                eprintln!("{} {} POLL task {id} ...", ts(), info());
                let result = task.future.as_mut().poll(&mut cx);

                match result {
                    Poll::Ready(()) => {
                        eprintln!("{} {} POLL task {id} -> Ready", ts(), info());
                        task.completed = true;
                    }
                    Poll::Pending => {
                        eprintln!("{} {} POLL task {id} -> Pending", ts(), info());
                    }
                }
            }

            if all_done {
                eprintln!("{} {} all tasks done, exiting", ts(), info());
                break;
            }

            if !any_polled {
                // No tasks were ready — park until a wake arrives
                eprintln!("{} {} PARK (no work)", ts(), info());
                std::thread::park();
                eprintln!("{} {} UNPARK", ts(), info());
            }
        }
    }
}

#[derive(Clone)]
struct DebugSpawner {
    queue: Arc<Mutex<VecDeque<Pin<Box<dyn Future<Output = ()>>>>>>,
    unparker: Arc<std::thread::Thread>,
}

impl DebugSpawner {
    fn spawn(&self, fut: impl Future<Output = ()> + 'static) {
        self.queue.lock().unwrap().push_back(Box::pin(fut));
        self.unparker.unpark();
    }
}

fn main() {
    START.get_or_init(Instant::now);
    eprintln!(
        "{} {} server starting (debug executor + tokio reactor)",
        ts(),
        info()
    );

    let tokio_rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let _guard = tokio_rt.enter();

    let executor = DebugExecutor::new();
    let spawner = executor.spawner();

    executor.run(async move {
        let listener = tokio::net::TcpListener::bind(ADDR).await.unwrap();
        eprintln!("{} {} listening on {ADDR}", ts(), info());

        loop {
            let (stream, peer) = listener.accept().await.unwrap();
            eprintln!("{} {} accepted from {peer}", ts(), info());

            let io = TokioIo::new(stream);

            spawner.spawn(async move {
                let result = http2::Builder::new(TokioExecutor::new())
                    .timer(TokioTimer::new())
                    .serve_connection(io, service_fn(hello))
                    .await;
                eprintln!("{} {} connection done: {result:?}", ts(), info());
            });
        }
    });
}
