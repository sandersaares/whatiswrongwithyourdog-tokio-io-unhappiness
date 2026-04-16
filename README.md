# Prerequisites

* Windows

# Instructions

1. `cargo build --release`
1. `.\target\release\server.exe`
1. `while ($true) { .\target\release\client.exe }`

Expected behavior: each run of the client is fast (milliseconds).

Actual behavior: on Windows, sometimes (1-10% of client runs) the server takes many seconds of spinning CPU to return from a single call to `tokio::io::poll_evented::PollEvented::poll_read()`.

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

* If the processor timeslice of the server is preempted, it can fall out of the problematic state, so testing on idle system is optimal.
