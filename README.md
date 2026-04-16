# What is special about this scenario?

The `server` crate is the special one:

* The `main()` thread uses `futures-executor` to run a custom async loop for HTTP request processing.
* HTTP request processing is done with Hyper and Tokio over HTTP2.
* For I/O, `server` uses a 1-worker Tokio multithreaded runtime, which the `main()` thread it bound to via `Handle::enter()`.
* Both the `main()` thread and the Tokio worker are pinned to the same processor to ensure execution is interleaved (greatly increases repro success probability).

The `client` crate just makes a couple of HTTP requests to `server` and measures how long it takes.

# Prerequisites

* Windows

# Instructions

1. `cargo build --release`
1. `.\target\release\server.exe`
1. `while ($true) { .\target\release\client.exe }`

Expected behavior: each run of the client is fast (milliseconds).

Actual behavior: on Windows, sometimes (1-10% of client runs) the server takes many seconds of spinning CPU to return from a single call to `tokio::io::poll_evented::PollEvented::poll_read()`. During this time, both the `main()` thread and the Tokio worker are busy.

The client is configured to warn + `sleep(10s)` when it encounters a run longer than 1 second, to simplify debugging.

Example output:

```
C:\Source\Oss\whatiswrongwithyourdog-tokio-io-unhappiness> while ($true) { .\target\release\client.exe }
total time taken: 2.7875637s
WARNING: total time exceeded 1 second
total time taken: 8.2463ms
total time taken: 7.3296ms
total time taken: 11.1569628s
WARNING: total time exceeded 1 second
```

Relevant factors:

* The repro is extremely timing-sensitive. If you have difficulty reproducing it, try wiggling some other window over the terminal window hosting the server. This tends to improve reproducibility quite a bit (tested with Windows Terminal + PowerShell as host).