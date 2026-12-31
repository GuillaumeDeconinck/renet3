# Project instructions

Renet3 is an independent fork of Renet2, itself a fork of Renet. It is a Rust
networking workspace for multiplayer games, including servers exposed directly
to the Internet. Preserve upstream attribution and the MIT OR Apache-2.0
licenses.

## Repository workflow

- Make every change on a new branch; do not commit changes directly to `main`.
- When changes are ready for review or merging, open a pull request. Do not
  merge changes directly without a pull request.
- Prefer squash merging pull requests.
- Keep changes focused and explain their behavior and validation in the pull
  request. Do not claim that an issue is fixed or tested without evidence.
- End every pull request description created with AI assistance with the exact
  disclaimer: `Created with the help of AI`.
- Mark pull requests as draft while work is incomplete or required checks have
  not finished successfully. Mark them ready only when the changes and checks
  are ready for review.

## Workspace map

- `renet3`: message channels, reliability, packet handling, and connection state.
- `renetcode3`: connection management, authentication, and packet protocol.
- `renet3_netcode`: transport integration, including UDP, in-memory,
  WebSocket, and WebTransport sockets behind feature flags.
- `bevy_renet3` and `bevy_replicon_renet3`: Bevy integrations.
- `renet3_setup`, `renet3_steam`, and `renet3_visualizer`: setup helpers,
  Steam transport, and network metrics UI.
- `examples`, `demo_bevy`, and `demo_chat`: examples and demos. The WASM
  example is excluded from the root workspace and has its own target needs.

## Networking changes

- Treat all network input, including input from connected clients, as
  untrusted. Validate lengths, indices, counts, and resource use before
  allocation or indexing; return errors instead of panicking on bad input.
- Preserve reliable and ordered delivery guarantees, bound work and memory,
  and consider loss, duplication, reordering, timeouts, and slow consumers.
- Check whether a change affects the wire format, existing clients, channel
  configuration, public API, or feature-gated transports. Call out breaking
  changes and update documentation when needed.
- Keep ACK and packet overhead in mind. Measure representative traffic before
  claiming a performance improvement or changing reliability tradeoffs.
- Add focused regression tests for behavioral fixes, including malformed input
  and relevant transport or feature combinations. Do not expose credentials,
  private keys, or sensitive player data in logs or examples.

## Validation

Run checks appropriate to the change and report what was and was not run.
The repository CI uses `cargo test`,
`cargo clippy --workspace --all-targets --all-features -- -D warnings`,
`cargo fmt --all --check`, `taplo fmt --check`, and a spelling check.
Some features require additional platforms or dependencies; state any limits.
Respect the user's instructions when they restrict executing code, tests, or
network access. For documentation-only changes, a focused diff review is
normally sufficient.
