# veyveytool-ipc

Same-user local IPC for the resident workspace and its CLI/hotkey clients,
built on `interprocess`'s Tokio local sockets.

- Transport: a Unix-domain socket on Unix (0600, in a caller-owned 0700
  directory; long paths fall back to a short owner-only temp directory) and a
  named pipe on Windows with an owner-only DACL.
- Frames: a 4-byte big-endian length, then the payload, with size limits checked
  before allocating.
- Deadlines: connecting, reading a whole frame and writing a whole frame each
  have one deadline (Tokio timers, so they hold on Windows too). An idle peer is
  not mistaken for a closed one.
- Server: a bounded pool of connection threads, so a long command never blocks a
  status probe; over the limit a client gets the caller's busy reply. Dropping
  the server stops it, waits for handlers and removes the socket file.

The API is synchronous (`connect`, `request`, `Server::bind/serve`) and works
from inside async code. Frame contents (commands, tokens, attachment identity)
belong to the caller; `veyveytool-core::ipc` defines the resident protocol.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Local socket
and named-pipe transport is powered by
[interprocess](https://github.com/kotauskas/interprocess) and
[tokio](https://tokio.rs/).
