# Instructions

1. `cargo build --release`
1. `cargo run --release server`
1. `cargo run --release client`

Expected behavior: all 5 client connections are handled by server near-instantly (milliseconds).
Actual behavior: on Windows, sometimes server takes up to 30+ seconds of spinning CPU to return from a single call to `tokio::io::poll_evented::PollEvented::poll_read()`.

# Leading theory

TODO