# Renet Alt

![MIT](https://img.shields.io/badge/license-MIT-blue.svg)
![Apache](https://img.shields.io/badge/license-Apache-blue.svg)

> [!WARNING]
> **Status: in development and being tested.** This project is developed with
> the help of AI. It is provided as is, without any guarantee. Review and test
> it yourself before relying on it.

Renet Alt is an independent fork of [Renet2](https://github.com/UkoeHB/renet2),
which is itself a fork of [Renet](https://github.com/lucaspoffo/renet). It is an
alternative, not a successor: it is not affiliated with or endorsed by the
authors of either project. It is maintained for the needs of its maintainer's
games, with the aim of fixing issues encountered in those games.

Its crates and Rust imports use the `renet_alt` name. They were named `renet3`
up to version 2.0.0-beta.2.

The Bevy integrations and demo were removed because this fork currently targets
a Unity project using a native Rust plugin. If the repository gains traction,
Bevy support could be added back based on community interest.

The repository pins Rust 1.101.0, and its packages require Rust 1.101 or newer.
The pin applies when working in this checkout; downstream projects choose their
own toolchain and must meet the packages' minimum Rust version.

## Crates

| Crate | Purpose |
|---|---|
| [`renet_alt`](renet_alt) | Message channels, reliability and fragmentation |
| [`renetcode_alt`](renetcode_alt) | Connections, authentication and encryption |
| [`renet_alt_netcode`](renet_alt_netcode) | UDP, in-memory, WebSocket and WebTransport sockets |
| [`renet_alt_setup`](renet_alt_setup) | Server and client setup helpers |
| [`renet_alt_steam`](renet_alt_steam) | Steam transport |

## Using the fork

The crates are not published on crates.io. To use the core and UDP transport
from this repository, add them to your game's `Cargo.toml`, with the same tag
for both:

```toml
renet_alt = { git = "https://github.com/GuillaumeDeconinck/renet_alt.git", tag = "v2.0.0-beta.3" }
renet_alt_netcode = { git = "https://github.com/GuillaumeDeconinck/renet_alt.git", tag = "v2.0.0-beta.3" }
```

Use the same tag for your clients, servers and any service that issues connect
tokens, since versions can have incompatible protocols. See the
[changelog](CHANGELOG.md) for breaking changes.

### Dependency updates

When working in this repository, Cargo 1.100 or newer waits three days after a
registry release before selecting it during dependency resolution. Existing
lockfile entries are retained, and registries without publish timestamps cannot
enforce the delay. Dependabot also waits three days for Cargo version updates;
its security updates are exempt. Older Cargo versions ignore this setting.

Each workspace commits its `Cargo.lock` so contributors can use the same
dependency versions; CI uses the root workspace's lockfile. Review lockfile
changes and run the security and relevant checks when updating dependencies.
If an urgent security fix is younger than three
days, review its advisory and release, then select its version explicitly:

```sh
CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update -p <crate> --precise <version>
```

This override applies to the entire resolution, including transitive
dependencies. Review every lockfile change and run the checks before merging.
The committed lockfile preserves the reviewed versions through the cooldown.
It does not control dependency versions in downstream games, which should
maintain their own lockfiles and security-update process.

Cargo does not apply this repository's configuration when a game uses Renet Alt
as a dependency. To use the same policy in a game, add the following to the
game's `.cargo/config.toml`:

```toml
[registry]
global-min-publish-age = "3 days"
```

## License

The library crates are available under either the [MIT license](LICENSE-MIT)
or the [Apache License, Version 2.0](LICENSE-APACHE), at your option. The
original copyright notices and project history are retained. Dependencies and
assets may have their own licenses.

## Features

Renet Alt is a networking library for Server/Client games. It is focused on fast-paced competitive games such as FPS, but is also suitable for slow-paced games.

Provides the following features:

- Server/Client connection management
- Message based communication using channels:
    - ReliableOrdered: guarantee of message delivery and order
    - ReliableUnordered: guarantee of message delivery but not order
    - Unreliable: no guarantee of message delivery or order
- Packet fragmentation and reassembly
- Authentication and encryption using [renetcode_alt](https://github.com/GuillaumeDeconinck/renet_alt/tree/main/renetcode_alt)
    - The underlying data transport/socket can be customized. Both unencrypted (e.g. UDP/in-memory) and encrypted (e.g. WebTransport/WebSocket) data transports are supported.
    - The `renetcode_alt` transport layer can be replaced with a custom one (e.g. `renet_alt_steam` has Stream transports that integrate with the message channel layer from `renet_alt`).
- Built-in UDP sockets, in-memory sockets, WebTransport sockets, and WebSocket sockets for flexible cross-platform networking using the `netcode` protocol.


## Differences from `renet`

### `netcode` protocol changes

Extended the original [netcode](https://github.com/mas-bandwidth/netcode) protocol, version 1.03, with:

- Optional packet encryption. This supports data transports that do their own encryption.
- Optional transport reliability. This supports data transports that are automatically reliable.
- Servers with multiple concurrent data transports (e.g. UDP sockets and WebTransport).

See `renetcode_alt/NETCODE_EXTENSIONS.md`.

### Additional features

- Built-in data transports: UDP, memory channels, WebTransport, WebSockets.
    - See [`examples`](examples) for a fully cross-platform demo.
- New `renet_alt_setup` crate for setting up cross-platform servers and clients.

### Improvements

- Reworked the reliability layer's ack protocol to reduce bandwidth. See `ConnectionConfig::ack_config`.
- Bandwidth and performance optimizations.
- Fixed security issues: [GHSA-v29p-3vj4-vg4f](https://github.com/mas-bandwidth/netcode/security/advisories/GHSA-v29p-3vj4-vg4f), [GHSA-3x95-24j9-7448](https://github.com/mas-bandwidth/netcode/security/advisories/GHSA-3x95-24j9-7448), [GHSA-8mrq-q9c6-h23v](https://github.com/mas-bandwidth/netcode/security/advisories/GHSA-8mrq-q9c6-h23v).


## Building docs

Build workspace docs (no WASM):
```
cargo doc --open --no-deps --all-features
```

Build WASM docs (`renet_alt_netcode` crate only):
```
cd renet_alt_netcode &&\
cargo doc --open --no-deps --no-default-features --features=wt_client_transport,ws_client_transport --target wasm32-unknown-unknown
```


## Channels

Renet Alt communication is message based, and channels describe how the messages should be delivered.
Channels are unidirectional. `ConnectionConfig::client_channels_config` describes the channels that the clients sends to the server, and `ConnectionConfig::server_channels_config` describes the channels that the server sends to the clients.

Each channel has its own configuration `ChannelConfig`:

```rust
// No guarantee of message delivery or order
let send_type = SendType::Unreliable {
    // For e.g. WebSocket transports.
    ordered_reliable_substrate: false
};
// Guarantee of message delivery and order
let send_type = SendType::ReliableOrdered {
    // If a message is lost, it is resent after about a round trip, and then less often, up to this duration.
    // Also used until the round trip time is measured.
    resend_time: Duration::from_millis(300)
};

// Guarantee of message delivery but not order
let send_type = SendType::ReliableUnordered {
    resend_time: Duration::from_millis(300)
};

let channel_config = ChannelConfig {
    // The id for the channel, must be unique within its own list,
    // but it can be repeated between the server and client lists.
    channel_id: 0,
    // Maximum number of bytes that the channel may hold without acknowledgement of messages before becoming full.
    max_memory_usage_bytes: 5 * 1024 * 1024, // 5 mebibytes
    send_type
};
```

## Usage

Renet Alt aims to have a simple API that is easy to integrate with any code base. Poll for new messages at the start of a frame with `update`. Call `send_packets` from the transport layer to send packets to the client/server.

These examples use `Unsecure` authentication, which is only suitable for development: connections are not protected, and clients choose their own id. In production, use `ServerAuthentication::Secure` with a private key, and have your backend send a new `ConnectToken` to the client for each connection attempt.

### Server

```rust
use renet_alt::{ConnectionConfig, DefaultChannel, RenetServer, ServerEvent};
use renet_alt_netcode::{NativeSocket, NetcodeServerTransport, ServerAuthentication, ServerSetupConfig};
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    time::{Duration, SystemTime},
};

let mut server = RenetServer::new(ConnectionConfig::test());

// Setup transport layer
const SERVER_ADDR: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 5000);
let socket: UdpSocket = UdpSocket::bind(SERVER_ADDR).unwrap();
let server_config = ServerSetupConfig {
    current_time: SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap(),
    max_token_lifetime: 300, // Must match the lifetime of connect tokens in seconds
    max_clients: 64,
    protocol_id: 0,
    socket_addresses: vec![vec![SERVER_ADDR]],
    authentication: ServerAuthentication::Unsecure
};
let mut transport = NetcodeServerTransport::new(server_config, NativeSocket::new(socket).unwrap()).unwrap();

// Your gameplay loop
loop {
    let delta_time = Duration::from_millis(16);

    // Receive new messages and update clients
    server.update(delta_time);
    if let Err(errors) = transport.update(delta_time, &mut server) {
        for error in errors {
            eprintln!("Transport error: {error}");
        }
    }

    // Check for client connections/disconnections
    while let Some(event) = server.get_event() {
        match event {
            ServerEvent::ClientConnected { client_id } => {
                println!("Client {client_id} connected");
            }
            ServerEvent::ClientDisconnected { client_id, reason } => {
                println!("Client {client_id} disconnected: {reason}");
            }
        }
    }

    // Receive message from channel
    for client_id in server.clients_id() {
        // The enum DefaultChannel describe the channels used by the default configuration
        while let Some(message) = server.receive_message(client_id, DefaultChannel::ReliableOrdered) {
            // Handle received message
        }
    }

    // Send a text message for all clients
    server.broadcast_message(DefaultChannel::ReliableOrdered, "server message");

    let client_id = 0;
    // Send a text message for all clients except for Client 0
    server.broadcast_message_except(client_id, DefaultChannel::ReliableOrdered, "server message");
    
    // Send message to only one client
    server.send_message(client_id, DefaultChannel::ReliableOrdered, "server message");
 
    // Send packets to clients using the transport layer
    transport.send_packets(&mut server);

    std::thread::sleep(delta_time); // Running at 60hz
}
```

#### Many clients

Packets that arrive between two updates wait in the receive buffer of the UDP socket, and are lost when it is full. `NativeSocket` requests 1 MiB, which fits about 2000 small packets on Linux. Servers with hundreds of clients can use more:

```rust
let socket = NativeSocket::new(socket).unwrap();
socket.set_recv_buffer_size(4 * 1024 * 1024).unwrap();
```

Linux limits the size to `net.core.rmem_max`. Its usual default only fits about 440 small packets, and it can be raised with `sysctl -w net.core.rmem_max=4194304`.

Encryption takes a large part of the time to send packets. Dedicated servers can enable the `ring` feature of `renet_alt_netcode` or `renet_alt_setup` to make it faster. It needs a C compiler to build.

Clients and games hosted by a player have few connections, so they don't need the feature. Packets are the same with and without it. Build the server and the client with separate `cargo build -p` commands, since Cargo can otherwise enable the feature for both.

### Client

```rust
use renet_alt::{ConnectionConfig, DefaultChannel, RenetClient};
use renet_alt_netcode::{ClientAuthentication, NativeSocket, NetcodeClientTransport};
use std::{
    net::{SocketAddr, UdpSocket},
    time::{Duration, SystemTime},
};

let mut client = RenetClient::new(ConnectionConfig::test(), false);

// Setup transport layer
let server_addr: SocketAddr = "127.0.0.1:5000".parse().unwrap();
let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
let current_time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap();
let authentication = ClientAuthentication::Unsecure {
    socket_id: 0,
    server_addr,
    client_id: 0,
    user_data: None,
    protocol_id: 0,
};

let mut transport = NetcodeClientTransport::new(current_time, authentication, NativeSocket::new(socket).unwrap()).unwrap();

// Your gameplay loop
loop {
    let delta_time = Duration::from_millis(16);
    // Receive new messages and update client
    client.update(delta_time);
    if let Err(error) = transport.update(delta_time, &mut client) {
        eprintln!("Disconnected: {error}");
        break;
    }

    if client.is_connected() {
        // Receive message from server
        while let Some(message) = client.receive_message(DefaultChannel::ReliableOrdered) {
            // Handle received message
        }
        
        // Send message
        client.send_message(DefaultChannel::ReliableOrdered, "client text");
    }
 
    // Send packets to server using the transport layer
    if let Err(error) = transport.send_packets(&mut client) {
        eprintln!("Disconnected: {error}");
        break;
    }

    std::thread::sleep(delta_time); // Running at 60hz
}
```

## Demos

You can check out the minimal [echo example](https://github.com/GuillaumeDeconinck/renet_alt/tree/main/renet_alt_netcode/examples) for basic usage of the library. Usage, from the root of the repository:

- Server: `cargo run --example echo_native -- server 5000`
- Client: `cargo run --example echo_native -- client 127.0.0.1:5000 CoolNickName`

The [load test](https://github.com/GuillaumeDeconinck/renet_alt/tree/main/renet_alt_netcode/examples/load_test.rs) measures a server with many clients, on one or two machines:

- `cargo run --release -p renet_alt_netcode --example load_test -- local --clients 256 --hz 60 --loss 2`

Or you can check out the cross-platform [echo example](https://github.com/GuillaumeDeconinck/renet_alt/tree/main/examples/) that demonstrates a multi-platform setup.

Or look at the chat demo for a more complex use of renet_alt:

<details><summary>Chat Demo</summary>
<br/>
Simple chat application made with egui to demonstrate how you could handle errors, states transitions and client self hosting:
<br/>
<br/>

[Chat Demo.webm](https://user-images.githubusercontent.com/35241085/180664911-0baf7b35-c9d4-43ff-b793-5955060adebc.webm)

[Repository](https://github.com/GuillaumeDeconinck/renet_alt/tree/main/demo_chat)
</details>

## Plugins

Check out [renet_alt_steam](https://github.com/GuillaumeDeconinck/renet_alt/tree/main/renet_alt_steam) if you want to use the steam transport layer instead of the default one.

Check out [renet_alt_setup](https://github.com/GuillaumeDeconinck/renet_alt/tree/main/renet_alt_setup) if you plan to use the `netcode` transports. It greatly simplifies setting up servers and clients for production environments.

## Visualizer

Check out [renet_alt_visualizer](https://github.com/GuillaumeDeconinck/renet_alt/tree/main/renet_alt_visualizer) for an egui plugin to plot metrics data from renet clients and servers:

https://user-images.githubusercontent.com/35241085/175834010-b1eafd77-7ea2-47dc-a915-a399099c7a99.mp4
