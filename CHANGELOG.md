# CHANGELOG

## 2.0.0 - 01/02/27

No code changes since 2.0.0-beta.4, and the wire format is the same. The changes since Renet2 1.0.2 are listed in the beta entries below.

## 2.0.0-beta.4 - 01/01/27

The wire format is the same as in 2.0.0-beta.3, so clients and servers can be updated separately.

### Breaking changes

- `ServerConnectToken::WasmWs` and the websocket connect metadata of `renet_alt_setup` need the new `ws_tokens` feature, which the WebSocket transports enable, so that other builds do not depend on `url`. The serialized form is unchanged.
- `WebServerDestination` is only available with the `wt_client_transport` or `wt_server_transport` feature of `renet_alt_netcode`, so that other builds do not depend on `url` and `hmac-sha256`.
- Remove the `renet_alt_visualizer` crate and the chat demo. Both remain available in version 2.0.0-beta.3.

### Fixes

- Fix `renet_alt_setup` not compiling on WASM with `client_full` and the `server` feature.
- Fix the client panicking in debug builds on a connect token that expires before its creation.

## 2.0.0-beta.3 - 01/01/27

The wire format is the same as in 2.0.0-beta.2, so clients and servers can be updated separately.

### Breaking changes

- Rename the project to Renet Alt, to make clear that it is not a successor of Renet or Renet2. The repository is now `GuillaumeDeconinck/renet_alt`.
- Rename the `renet3` crates to `renet_alt`, and `renetcode3` to `renetcode_alt`. For example, `renet3_netcode` is now `renet_alt_netcode`. Names of types do not change.
- Rename `setup_renet3_client`, `setup_combo_renet3_server` and `setup_combo_renet3_server_with_key` to `setup_renet_alt_client`, `setup_combo_renet_alt_server` and `setup_combo_renet_alt_server_with_key`.

## 2.0.0-beta.2 - 01/01/27

The wire format is the same as in 2.0.0-beta.1, so clients and servers can be updated separately.

### Additions

- Add `NativeSocket::set_recv_buffer_size`, for servers with many clients.
- Add a load test example.
- Add the optional `ring` feature to `renetcode3`, `renet3_netcode` and `renet3_setup`, which encrypts packets faster on servers with many clients. The packets are the same, so clients do not need it.

### Behavior changes

- Reliable messages are resent when their ack is late for the measured round trip time, instead of after a fixed `resend_time`. It is now the delay until the round trip time is measured, and limits how much the delay grows with each resend.
- `NativeSocket::new` raises the receive buffer of the socket to 1 MiB, if the system allows it and it is not larger already.
- `NetcodeServerTransport` receives up to 4 packets per update for each of its `max_clients` by default, and at least 256. A limit set with `set_max_packets_per_update` is not changed.
- Channels limit the number of received messages that they hold, to one per 64 bytes of `max_memory_usage_bytes` and at least 16384. As with the memory limit, unreliable channels drop new messages and reliable channels disconnect.
- `SteamClientTransport::send_packets` logs errors of single packets instead of returning them, and only returns errors of the flush.

### Fixes

- Send disconnect packets 10 times on unreliable sockets, so the other side does not have to time out if one is lost.
- Return an error for packets that are too short on sockets that do their own encryption.
- Reject connection responses with the challenge of another client or connect token.
- Fix received messages and expired message fragments using more memory than the channel limits.
- Fix disconnects when packets arrive late while many others are missing.
- Fix the Steam transports not flushing packets after a send error.
- Fix the visualizer panicking in debug builds if all values of a graph are zero.
- Fix `RenetServer::new_local_client` using the channels of the server.
- Return an error instead of panicking for connect tokens without a server address.

## 2.0.0-beta.1 - 12/31/26

First version of the Renet3 fork, based on Renet2 1.0.2. The new `netcode` protocol version has not been tested in a released game yet.

### Breaking changes

- Rename the `renet2` crates to `renet3`, and `renetcode2` to `renetcode3`.
- Remove the Bevy and Bevy Replicon integrations, including the Bevy features of the remaining crates.
- Require Rust 1.101.
- Update `renetcode3` to version 1.03 of the `netcode` protocol. **Breaking change to connect tokens and packets**: clients, servers and services that issue connect tokens must be updated together. Previous versions are refused.
  - [GHSA-8mrq-q9c6-h23v](https://github.com/mas-bandwidth/netcode/security/advisories/GHSA-8mrq-q9c6-h23v): encryption nonce reuse when a connect token is used by several connection attempts or servers. Each connection attempt now has its own packet keys.
  - A connect token can only be used by one connection attempt on a server, even if that attempt did not finish connecting. Request a new token for each attempt.
  - Servers forget a pending client when it disconnects during the handshake.
  - `NetcodeClient::disconnect` returns `None` if the server has not responded yet.
  - `Packet` has new fields for the client salt and server nonce, and `NetcodeError` has a new `InvalidPacketSize` variant.

### Behavior changes

- `NetcodeClientTransport::update` no longer returns `ConnectionReset` errors. A client connecting to a closed port times out, or tries the next address in its connect token.
- `NetcodeServerTransport::update` receives a limited number of packets from each socket, and continues in the next update.
- The WebSocket server limits the number and duration of unfinished handshakes, and disconnects clients whose outgoing queue is full instead of dropping packets.

### Fixes

- Fix panics and incorrect memory accounting caused by malformed message fragments.
- Fix clients failing to connect when the server's first keepalive is lost.
- Fix clients never timing out if sending to a stopped server on Windows.
- Fix replayed handshake packets keeping the slot of a disconnected client in use.
- Fix clients rejecting packets from the next server in their connect token as replays.
- Fix `NetcodeServer::set_max_clients` not adding slots when raising the limit, and pending clients exceeding a lowered limit.
- Fix oversized datagrams on Windows, and other socket errors, disrupting the server's update.
- Fix memory leaks from incomplete unreliable messages, and from late fragments of `ReliableUnordered` messages.
- Fix the order of deferred messages, and large messages never being sent, in channels using `ordered_reliable_substrate`.
- Fix the WebSocket server dropping received packets when its queue is full.
- Fix bandwidth statistics being infinite or NaN at startup.

## 1.0.2 - 12/11/26

- Fix potential panics in `renetcode2`: [GHSA-p4vx-8g65-v56q](https://github.com/UkoeHB/renet2/security/advisories/GHSA-p4vx-8g65-v56q).
- Fix client zombification issue in `renetcode2`: [GHSA-35rr-vvh3-mj56](https://github.com/UkoeHB/renet2/security/advisories/GHSA-35rr-vvh3-mj56).
- Fix pending client handling when a pending client restarts with a new connect token.


## 1.0.1 - 11/15/26

- Fix `renet2_netcode::NetcodeServerTransport` events to properly attribute disconnects to clients that manually disconnect.
- Update `quinn` to v0.11.12.


## 1.0.0 - 10/16/26

- Remove sequences from unreliable packets and acks in the `renet2` reliability layer. **Breaking change to packet serialization**
  - A sequence will be sent occasionally for rtt calculations, which may use the new `Packet::Sequence` type if there are no acks or otherwise inlined with ack ranges.
- End ack bursts early if possible.
- Move `netcode` keepalives after generating packets in the reliability layer to reduce redundant packets.
- Harden connect token server handling in `renetcode2`.
  - [GHSA-v29p-3vj4-vg4f](https://github.com/mas-bandwidth/netcode/security/advisories/GHSA-v29p-3vj4-vg4f): connect token reuse after server restart or client disconnect
    - Added `ServerConfig::max_token_lifetime` which should match the expire duration of `ConnectTokens`. Tokens will be rejected if they expire before `server start time + max token lifetime`.
    - Tokens will be rejected if they are reused after a disconnect or partially-established but then denied connection.
    - Tokens may now fail if you issue too many and they fill up the internal buffer (max length: 2048). Old tokens must expire to open token slots.
  - [GHSA-3x95-24j9-7448](https://github.com/mas-bandwidth/netcode/security/advisories/GHSA-3x95-24j9-7448): nonce reuse between global and per-client packets
    - `NetcodeServerTransport` global sequences now start at 2^63 on server start (internal fix).


## 0.19.0 - 10/12/26

- Update to `bevy` v0.20.
- Update to `bevy_replicon` v0.45.


## 0.18.0 - 10/12/26

- Minimize temp allocations in `renet2::RenetClient` and `renet2::channel` by reusing buffers.
- Refactor packet handling in `renet2::RenetClient` to avoid allocating when consuming packets.
- Rework ack packet serialization for better deserialization handling. **Breaking change to packet serialization**
- Inline ack ranges when possible to cut down on packet count. **Breaking change to packet serialization**
- Security: Validate packet sequences on deserialization.
- Rework ack protocol to use a burst mechanism and ack resend timeout so acks don't run in an unlimited loop. `AckConfig` added to `ConnectionConfig` for `RenetServer` and `RenetClient`.


## 0.17.1 - 10/05/26

- Use observers to send best-effort disconnect messages when transport resources are removed. These messages have no delivery guarantees.


## 0.17.0 - 10/01/26

- Rust edition 2021 -> 2024.


## 0.16.3 - 09/27/26

- Add `has_client` and `clients_id_iter` methods to server transports.


## 0.16.2 - 09/17/26

- Fix: disconnect Steam transport on renet client disconnect.


## 0.16.1 - 09/17/26

- Fix: allow Steam server transport to work along with the netcode transport.
- Fix: disconnect logic for the Steam server transport.

## 0.16.0 - 07/11/26

- Update to `bevy` v0.19.
- Update to `bevy_replicon` v0.41.

## 0.15.0 - 05/24/26

- Update to `steamworks` v0.13.

## 0.14.0 - 04/18/26

- Do not discard messages with using unreliable renet2 channels on top of a reliable transport like WebSockets when reliability is required.

## 0.13.0 - 01/15/26

- Update to `bevy` 0.18 and `bevy_replicon` 0.38.
- Misc compile/clippy/formatting fixes.

## 0.12.1 - 01/03/26

- Replace `doc_auto_cfg` with `doc_cfg`.

## 0.12.0 - 01/02/26

- Update to `bevy_replicon` 0.37.

## 0.11.0 - 11/03/25

- Update to `bevy` 0.17 and `bevy_replicon` 0.36.

## 0.10.0 - 06/20/25

- Update to `bevy_replicon` 0.34.
  - Trigger disconnect when entities with `ConnectedClient` are despawned.

## 0.9.1 - 04/27/25

- Fix compile error with `bevy` Resource derives.

## 0.9.0 - 04/27/25

- Remove `/ws` path from websocket URLs.
- Update to `bevy` v0.16.

## 0.8.1 - 04/08/25

- Set upper bound of range of Firefox versions where webtransport was not fully supported (broken range: v133 - v135).

## 0.8.0 - 04/05/25

- Update `wtransport` to v0.6 in `renet2_netcode`.

## 0.7.0 - 03/24/25

- Update `bevy_replicon` to v0.32.

## 0.6.0 - 03/23/25

- Update `bevy_replicon` to v0.31.

## 0.5.0 - 02/21/25

- Add `WebSocketAcceptor::Plain::has_tls_proxy` field to fix setup bug when there is TLS via proxy.

## 0.4.0 - 02/19/25

- Fix panics in `renet2_setup::ClientCounts` methods.
- Update `GameServerSetupConfig` to include proxy IPs and allow proxy TLS for websockets.

## 0.3.0 - 02/07/25

- Replace `renet2_setup` crate's `ws_certs` feature with `ws-native-tls` and `ws-rustls` features.

## 0.2.0 - 02/06/25

- Add `renet2_setup` crate.
- Remove panics from `WebTransportServerConfig` API.
- Update `bevy_replicon` to v0.30.

## 0.1.2 - 02/03/25

- Allow non-`SocketAddr` urls in `WebSocketClientConfig`.

## 0.1.1 - 01/15/25

- Fix `webtransport_is_available_with_cert_hashes()` to detect if in a buggy Firefox version. See https://phabricator.services.mozilla.com/D231479

## 0.1.0 - 12/23/24

- Update `renet2` sub-crate dependencies.
  - `rustls`: 0.21 -> 0.23.5
  - `quinn`: 0.10 -> 0.11.6
  - `rcgen`: 0.12 -> 0.13
- Split `TransportSocket` into separate `ServerSocket`/`ClientSocket` traits.
- Add `webtransport_is_available()`/`webtransport_is_available_with_cert_hashes()` helpers for WASM clients.
- Add support for reliable transport sockets.
  - Add `TransportSocket::is_reliable`. It's true for in-memory sockets and WebSockets, and false for UDP and WebTransport.
  - Add `has_reliable_socket` argument to `RenetClient::new`
- Add WebSocket server and client. The client is WASM-only.
- Replace `h3` dependency with `wtransport` for WebTransport backend.

## 0.0.7 - 12/02/24

- Add section to README about building docs. Fixup doc links.
- Update `demo_bevy` workspace crate to bevy v0.14.
- Rename `ConnectionConfig::default()` to `ConnectionConfig::test()` and add constructor methods.
- Update to `bevy` v0.15.

## 0.0.6 - 09/22/24

- Remove `bevy_renet2` dependency on `bevy_window`.
- Properly clean up WebTransport client's reader stream.
- Update to `bevy_replicon` v0.28.1.
- Implement `Clone` for `MemorySocketClient` and `MemorySocketChannels`.
- Client ids for memory transports must now be manually defined. Note that in `bevy_replicon` client id `0` is reserved for listen servers.
- Update `bevy_replicon_renet2` to re-export the `client` and `server` features from `bevy_replicon`.

## 0.0.5 - 07/04/2024

- Update to Bevy v0.14.

## 0.0.4 - 06/26/2024

- Update `WebTransportClientConfig` to use `WebServerDestination`, which allows connecting to a WebTransport server via URL (useful when your server has certs for a domain name).
- Update `h3` dependencies for the WebTransport server in the `renet2` crate to depend on the `h3-v0.0.4` tag.
- Fix `disconnect_on_exit`. See [renet #158](https://github.com/lucaspoffo/renet/pull/158).
- Bump `bevy_replicon_renet2` to v0.0.4 for `bevy_replicon` v0.26.
- Loosen `cfg` on `webtransport_socket` module.

## 0.0.3 - 05/24/2024

- Add `bevy_replicon_renet2` sub-crate.
- Add `client_should_update` run condition to `bevy_renet2` to fix disconnect bug.

## 0.0.2 - 05/07/2024

- Fix WebTransport server panicking on construction when not inside a tokio runtime.

## 0.0.1 - 03/29/2024

- Forked from `renet`.
  - Implement `Reflect` on `ClientId`. See [renet #130](https://github.com/lucaspoffo/renet/pull/130).
  - Optimize `bevy_renet2` builds. See [renet #104](https://github.com/lucaspoffo/renet/pull/104).
  - Refactor RenetClient so channels are accessed more efficiently. See [renet #154](https://github.com/lucaspoffo/renet/pull/154).
  - Update `bevy_renet2` so client systems don't run when the client is disconnected. See [renet #134](https://github.com/lucaspoffo/renet/pull/134).
  - Add `TransportSocket` trait for injecting the source of unreliable packets to netcode transports. See [renet #145](https://github.com/lucaspoffo/renet/pull/145).
  - Add optional encryption to `renetcode2` to support sockets that handle encryption internally. See [renet #149](https://github.com/lucaspoffo/renet/pull/149).
  - Refactor `NetcodeServer` to allow multiple underlying sockets. See [renet #150](https://github.com/lucaspoffo/renet/pull/150).
  - Add memory-channels transport socket. See [renet #117](https://github.com/lucaspoffo/renet/pull/117).
  - Add WebTransport server and client implementations of TransportSocket. See [renet #107](https://github.com/lucaspoffo/renet/pull/107).
