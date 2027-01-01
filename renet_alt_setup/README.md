Utilities for setting up cross-platform `renet_alt` servers and clients.


## Server workflow

1. Define a [`GameServerSetupConfig`] for your server.
1. Collect the number of clients who will use each connection type into [`ClientCounts`].
    - Clients can send the server their preferred [`ConnectionType`] to aid in this (see the client workflow below). You can also assign each connection type to the max number of clients for a simpler approach (note: no `tokio` runtime will be spawned if there are zero WASM clients).
1. Make a [`ConnectionConfig`](renet_alt::ConnectionConfig) with the channels for your renet_alt connection with clients.
    - This should match the [`ConnectionConfig`](renet_alt::ConnectionConfig) used by your clients.
1. Call [`setup_combo_renet_alt_server`] to get [`RenetServer`](renet_alt::RenetServer), [`NetcodeServerTransport`](renet_alt_netcode::NetcodeServerTransport), and [`ConnectMetas`].
1. Drive the [`RenetServer`](renet_alt::RenetServer) and [`NetcodeServerTransport`](renet_alt_netcode::NetcodeServerTransport) forward.
1. Use the [`ConnectMetas`] to create [`ServerConnectTokens`](ServerConnectToken) for clients based on their [`ConnectionTypes`](ConnectionType) (see the client workflow below).
    - Metas can be stored on a separate server from the game server and used to generate new connect tokens ad hoc (useful if clients disconnect and reconnect).

### In-memory connections

Add in-memory clients to [`ClientCounts`] and follow the above steps.

### WebTransport certificates

This crate uses self-signed certificates to set up webtransport servers. Self-signed certificates only last 2 weeks, so if your game server lives longer than that and you need webtransport, then you should use the underlying renet_alt/renet_alt_netcode APIs instead of this crate.

Self-signed certificates are not supported everywhere. We assume clients will fall back to websockets if webtransport with self-signed certs are unavailable. [`ConnectionType::inferred`] will detect the best connection type for each client.

### WebSocket TLS

Websocket TLS requires a domain name in [`GameServerSetupConfig`] and the locations of PEM-encoded cert files (e.g. generated with Let's Encrypt). You must specify the `ws-native-tls` or `ws-rustls` feature in addition to `ws_server_transport` in order to use websocket certs. Note that `ws-native-tls` requires OpenSSL, which may need to be installed separately on your server.

If using `ws-rustls`, the configured default rustls provider is used; AWS-LC is used when no default is installed.

### WebSocket URLs

WebSocket connect tokens and metadata contain URLs. They need the `ws_tokens` feature, which `ws_server_transport` and `ws_client_transport` enable, so that other builds do not depend on `url`. A backend that passes WebSocket metadata or tokens along without running a WebSocket transport has to enable `ws_tokens`.

### `tokio`

A default `tokio` runtime is set up if a server needs webtransport or websockets. If you want to reuse that runtime for something else like a webserver, use `enfync::builtin::native::TokioHandle::adopt_or_default` to get a handle to it for spawning tokio tasks.


## Client workflow

1. Send your [`ConnectionType`] to the game backend.
    - Use [`ConnectionType::inferred`] to construct it.
1. Receive [`ServerConnectToken`] from the game backend.
1. Make a connect pack with [`ClientConnectPack::new`].
1. Make a [`ConnectionConfig`](renet_alt::ConnectionConfig) with the channels for your renet_alt connection with the server.
    - This should match the [`ConnectionConfig`](renet_alt::ConnectionConfig) used by the server.
1. Call [`setup_renet_alt_client`] to get [`RenetClient`](renet_alt::RenetClient) and [`NetcodeClientTransport`](renet_alt_netcode::NetcodeClientTransport).
1. Drive the [`RenetClient`](renet_alt::RenetClient) and [`NetcodeClientTransport`](renet_alt_netcode::NetcodeClientTransport) forward.

### In-memory connections

Receive [`ServerConnectToken::Memory`] from the local server (running in-memory with the client) and follow the above steps.
