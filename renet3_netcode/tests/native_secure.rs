#![cfg(all(feature = "native_transport", not(target_family = "wasm")))]

use std::{
    io,
    net::{SocketAddr, UdpSocket},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use renet3::{ConnectionConfig, DefaultChannel, RenetClient, RenetServer};
use renet3_netcode::{
    ClientAuthentication, ClientSocket, ConnectToken, NETCODE_USER_DATA_BYTES, NativeSocket, NetcodeClientTransport,
    NetcodeServerTransport, NetcodeTransportError, ServerAuthentication, ServerSetupConfig,
};

const KEY: [u8; 32] = [7; 32];
const PROTOCOL: u64 = 123;
const CLIENT: u64 = 42;
const NOW: Duration = Duration::from_secs(1000);
const TICK: Duration = Duration::from_millis(10);

#[derive(Debug)]
struct DropNext {
    socket: NativeSocket,
    armed: Arc<AtomicBool>,
    dropped: Arc<AtomicUsize>,
}

impl ClientSocket for DropNext {
    fn is_encrypted(&self) -> bool {
        ClientSocket::is_encrypted(&self.socket)
    }
    fn is_reliable(&self) -> bool {
        ClientSocket::is_reliable(&self.socket)
    }
    fn addr(&self) -> io::Result<SocketAddr> {
        ClientSocket::addr(&self.socket)
    }
    fn is_closed(&mut self) -> bool {
        ClientSocket::is_closed(&mut self.socket)
    }
    fn close(&mut self) {
        ClientSocket::close(&mut self.socket)
    }
    fn preupdate(&mut self) {
        ClientSocket::preupdate(&mut self.socket)
    }
    fn try_recv(&mut self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        ClientSocket::try_recv(&mut self.socket, buffer)
    }
    fn postupdate(&mut self) {
        ClientSocket::postupdate(&mut self.socket)
    }
    fn send(&mut self, addr: SocketAddr, packet: &[u8]) -> Result<(), NetcodeTransportError> {
        if self.armed.swap(false, Ordering::SeqCst) {
            self.dropped.fetch_add(1, Ordering::SeqCst);
            Ok(())
        } else {
            ClientSocket::send(&mut self.socket, addr, packet)
        }
    }
}

struct Pair {
    server: RenetServer,
    server_transport: NetcodeServerTransport,
    client: RenetClient,
    client_transport: NetcodeClientTransport,
    drop_next: Arc<AtomicBool>,
    dropped: Arc<AtomicUsize>,
}

impl Pair {
    fn new(token_key: &[u8; 32]) -> Self {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = socket.local_addr().unwrap();
        let config = ServerSetupConfig {
            current_time: NOW,
            max_token_lifetime: 30,
            max_clients: 4,
            protocol_id: PROTOCOL,
            socket_addresses: vec![vec![addr]],
            authentication: ServerAuthentication::Secure { private_key: KEY },
        };
        let server_transport = NetcodeServerTransport::new(config, NativeSocket::new(socket).unwrap()).unwrap();
        let data = [91; NETCODE_USER_DATA_BYTES];
        let token = ConnectToken::generate(NOW, PROTOCOL, 30, CLIENT, 5, 0, vec![addr], Some(&data), token_key).unwrap();
        let drop_next = Arc::new(AtomicBool::new(false));
        let dropped = Arc::new(AtomicUsize::new(0));
        let client_socket = DropNext {
            socket: NativeSocket::new(UdpSocket::bind("127.0.0.1:0").unwrap()).unwrap(),
            armed: drop_next.clone(),
            dropped: dropped.clone(),
        };
        let client_transport =
            NetcodeClientTransport::new(NOW, ClientAuthentication::Secure { connect_token: token }, client_socket).unwrap();
        Self {
            server: RenetServer::new(ConnectionConfig::test()),
            server_transport,
            client: RenetClient::new(ConnectionConfig::test(), false),
            client_transport,
            drop_next,
            dropped,
        }
    }

    fn tick(&mut self) {
        self.client.update(TICK);
        self.client_transport.update(TICK, &mut self.client).unwrap();
        self.client_transport.send_packets(&mut self.client).unwrap();
        self.server.update(TICK);
        self.server_transport.update(TICK, &mut self.server).unwrap();
        self.server_transport.send_packets(&mut self.server);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn secure_udp_recovers_from_dropped_datagram_and_disconnects() {
    let mut pair = Pair::new(&KEY);
    for _ in 0..200 {
        pair.tick();
        if pair.client_transport.is_connected() && pair.server.is_connected(CLIENT) {
            break;
        }
    }
    assert!(pair.client_transport.is_connected());
    assert!(pair.server.is_connected(CLIENT));
    assert_eq!(pair.server_transport.user_data(CLIENT), Some([91; NETCODE_USER_DATA_BYTES]));

    // A separate peer sends malformed traffic to the publicly reachable socket.
    let stranger = UdpSocket::bind("127.0.0.1:0").unwrap();
    let server_addr = pair.server_transport.addresses()[0];
    for packet in [&[][..], &[0xff][..], &[0; 16][..]] {
        stranger.send_to(packet, server_addr).unwrap();
    }

    let large = vec![0x5a; 4096];
    pair.client
        .send_message(DefaultChannel::ReliableOrdered, b"first".to_vec())
        .unwrap();
    pair.client.send_message(DefaultChannel::ReliableOrdered, large.clone()).unwrap();
    pair.drop_next.store(true, Ordering::SeqCst);
    let mut received = Vec::new();
    for _ in 0..400 {
        pair.tick();
        while let Some(message) = pair.server.receive_message(CLIENT, DefaultChannel::ReliableOrdered) {
            received.push(message.to_vec());
        }
        if received.len() == 2 {
            break;
        }
    }
    assert_eq!(pair.dropped.load(Ordering::SeqCst), 1);
    assert_eq!(received, [b"first".to_vec(), large]);

    pair.server
        .send_message(CLIENT, DefaultChannel::ReliableOrdered, b"reply".to_vec())
        .unwrap();
    let mut reply = None;
    for _ in 0..200 {
        pair.tick();
        reply = pair.client.receive_message(DefaultChannel::ReliableOrdered);
        if reply.is_some() {
            break;
        }
    }
    assert_eq!(&reply.unwrap()[..], b"reply");

    pair.client_transport.disconnect();
    for _ in 0..200 {
        pair.server.update(TICK);
        pair.server_transport.update(TICK, &mut pair.server).unwrap();
        if !pair.server.is_connected(CLIENT) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!pair.server.is_connected(CLIENT));
}

#[test]
fn secure_udp_rejects_token_signed_with_wrong_key() {
    let mut pair = Pair::new(&[8; 32]);
    for _ in 0..200 {
        pair.tick();
        assert!(!pair.server.is_connected(CLIENT));
        assert_eq!(pair.server_transport.connected_clients(), 0);
    }
    assert!(!pair.client_transport.is_connected());
}
