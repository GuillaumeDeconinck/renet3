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

use renet_alt::{ConnectionConfig, DefaultChannel, RenetClient, RenetServer};
use renet_alt_netcode::{
    ClientAuthentication, ClientSocket, ConnectToken, NETCODE_USER_DATA_BYTES, NativeSocket, NetcodeClientTransport,
    NetcodeDisconnectReason, NetcodeServerTransport, NetcodeTransportError, ServerAuthentication, ServerSetupConfig,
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
    armed_receive: Arc<AtomicBool>,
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
        let received = ClientSocket::try_recv(&mut self.socket, buffer)?;
        if self.armed_receive.swap(false, Ordering::SeqCst) {
            self.dropped.fetch_add(1, Ordering::SeqCst);
            return ClientSocket::try_recv(&mut self.socket, buffer);
        }
        Ok(received)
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
    drop_next_received: Arc<AtomicBool>,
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
        let drop_next_received = Arc::new(AtomicBool::new(false));
        let dropped = Arc::new(AtomicUsize::new(0));
        let client_socket = DropNext {
            socket: NativeSocket::new(UdpSocket::bind("127.0.0.1:0").unwrap()).unwrap(),
            armed: drop_next.clone(),
            armed_receive: drop_next_received.clone(),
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
            drop_next_received,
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
    pair.client.send_message(DefaultChannel::ReliableOrdered, b"first".to_vec());
    pair.client.send_message(DefaultChannel::ReliableOrdered, large.clone());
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

    pair.server.send_message(CLIENT, DefaultChannel::ReliableOrdered, b"reply".to_vec());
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

/// Windows reports an error when receiving a datagram that is larger than the buffer.
#[test]
fn oversized_datagrams_do_not_interrupt_server() {
    let mut pair = Pair::new(&KEY);
    let server_addr = pair.server_transport.addresses()[0];
    let stranger = UdpSocket::bind("127.0.0.1:0").unwrap();

    for _ in 0..200 {
        for _ in 0..3 {
            stranger.send_to(&[0; 2000], server_addr).unwrap();
        }
        // Panics if the server reports an error.
        pair.tick();
        if pair.client_transport.is_connected() && pair.server.is_connected(CLIENT) {
            return;
        }
    }
    panic!("client did not connect");
}

/// Windows reports an error on the client's socket for each packet that it sent to a closed port.
#[test]
fn client_times_out_after_server_socket_closes() {
    let mut pair = Pair::new(&KEY);
    for _ in 0..200 {
        pair.tick();
        if pair.client_transport.is_connected() {
            break;
        }
    }
    assert!(pair.client_transport.is_connected());

    let Pair {
        server_transport,
        mut client,
        mut client_transport,
        ..
    } = pair;
    drop(server_transport);

    // The timeout is 5 seconds.
    let tick = Duration::from_millis(100);
    for _ in 0..60 {
        client.update(tick);
        client_transport.update(tick, &mut client).unwrap();
        if client_transport.is_disconnected() {
            assert_eq!(
                client_transport.disconnect_reason(),
                Some(NetcodeDisconnectReason::ConnectionTimedOut)
            );
            return;
        }
        client.send_message(DefaultChannel::Unreliable, vec![1; 100]);
        client_transport.send_packets(&mut client).unwrap();
        // Lets the error for the sent packet arrive.
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("client did not time out");
}

fn connected_pair() -> Pair {
    let mut pair = Pair::new(&KEY);
    for _ in 0..200 {
        pair.tick();
        if pair.client_transport.is_connected() && pair.server.is_connected(CLIENT) {
            // Receive the packets that are still on their way.
            pair.tick();
            pair.client_transport.update(TICK, &mut pair.client).unwrap();
            return pair;
        }
    }
    panic!("client did not connect");
}

/// Otherwise the server would keep the client until it times out.
#[test]
fn server_notices_disconnect_if_a_packet_is_lost() {
    let mut pair = connected_pair();

    pair.drop_next.store(true, Ordering::SeqCst);
    pair.client_transport.disconnect();
    assert_eq!(pair.dropped.load(Ordering::SeqCst), 1);

    // Less than the timeout of 5 seconds
    for _ in 0..20 {
        pair.server_transport.update(TICK, &mut pair.server).unwrap();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!pair.server.is_connected(CLIENT));
}

#[test]
fn client_notices_disconnect_if_a_packet_is_lost() {
    let mut pair = connected_pair();

    pair.drop_next_received.store(true, Ordering::SeqCst);
    pair.server_transport.disconnect_all(&mut pair.server);

    // Less than the timeout of 5 seconds
    for _ in 0..20 {
        let _ = pair.client_transport.update(TICK, &mut pair.client);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(pair.dropped.load(Ordering::SeqCst), 1);
    assert_eq!(
        pair.client_transport.disconnect_reason(),
        Some(NetcodeDisconnectReason::DisconnectedByServer)
    );
}
