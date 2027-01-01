use renetcode_alt::{
    ClientAuthentication, ConnectToken, NetcodeClient, NetcodeServer, ServerAuthentication, ServerConfig, ServerResult, ServerSocketConfig,
};
use std::{net::SocketAddr, time::Duration};

const KEY: &[u8; 32] = b"an example very very secret key.";
const PROTOCOL_ID: u64 = 7;
const CLIENT_ID: u64 = 4;
/// Longer than the interval at which clients repeat handshake packets.
const TICK: Duration = Duration::from_millis(300);

fn client_addr() -> SocketAddr {
    "127.0.0.1:3000".parse().unwrap()
}

/// Returns a server that accepted a client, and that client, which did not receive the server's keepalive.
fn connect_with_lost_keepalive() -> (NetcodeServer, NetcodeClient) {
    let mut server = NetcodeServer::new(ServerConfig {
        current_time: Duration::ZERO,
        max_token_lifetime: 30,
        max_clients: 16,
        protocol_id: PROTOCOL_ID,
        sockets: vec![ServerSocketConfig::new(vec!["127.0.0.1:5000".parse().unwrap()])],
        authentication: ServerAuthentication::Secure { private_key: *KEY },
    });
    let connect_token = ConnectToken::generate(Duration::ZERO, PROTOCOL_ID, 30, CLIENT_ID, 5, 0, server.addresses(0), None, KEY).unwrap();
    let mut client = NetcodeClient::new(Duration::ZERO, ClientAuthentication::Secure { connect_token }).unwrap();

    let (request, _) = client.generate_ping().unwrap();
    match server.process_packet(0, client_addr(), request) {
        ServerResult::ConnectionAccepted { payload, .. } => client.process_packet(payload),
        other => panic!("expected ConnectionAccepted, got {other:?}"),
    };
    let (response, _) = client.generate_ping().unwrap();
    let result = server.process_packet(0, client_addr(), response);
    assert!(matches!(result, ServerResult::ClientConnected { .. }));
    assert!(!client.is_connected());

    (server, client)
}

/// The server sends payloads every tick, so it never sends a keepalive for being idle.
fn tick_with_payload(server: &mut NetcodeServer, client: &mut NetcodeClient) {
    server.update(TICK);
    client.update(TICK);
    let (_, _, payload) = server.generate_payload_packet(0, CLIENT_ID, &[1; 100]).unwrap();
    client.process_packet(payload);
    assert_eq!(server.generate_client_ping(0, CLIENT_ID), ServerResult::None);
}

#[test]
fn client_connects_after_losing_keepalives() {
    let (mut server, mut client) = connect_with_lost_keepalive();

    // The answer to the first repeated response is also lost.
    for lost in [true, false] {
        tick_with_payload(&mut server, &mut client);
        assert!(!client.is_connected());

        let (response, _) = client.generate_ping().unwrap();
        match server.process_packet(0, client_addr(), response) {
            ServerResult::PacketToSend { payload, addr, socket_id } => {
                assert_eq!((addr, socket_id), (client_addr(), 0));
                if !lost {
                    client.process_packet(payload);
                }
            }
            other => panic!("expected a keepalive, got {other:?}"),
        }
    }
    assert!(client.is_connected());
    assert_eq!(server.connected_clients(), 1);

    // The connection works in both directions.
    let (_, _, packet) = server.generate_payload_packet(0, CLIENT_ID, b"from server").unwrap();
    assert_eq!(client.process_packet(packet), Some(&b"from server"[..]));
    let (_, packet) = client.generate_payload_packet(b"from client").unwrap();
    assert_eq!(
        server.process_packet(0, client_addr(), packet),
        ServerResult::Payload {
            client_id: CLIENT_ID,
            payload: b"from client"
        }
    );
}

#[test]
fn ignores_responses_from_confirmed_client() {
    let (mut server, mut client) = connect_with_lost_keepalive();
    tick_with_payload(&mut server, &mut client);

    let (response, _) = client.generate_ping().unwrap();
    let mut late_response = response.to_vec();
    match server.process_packet(0, client_addr(), response) {
        ServerResult::PacketToSend { payload, .. } => client.process_packet(payload),
        other => panic!("expected a keepalive, got {other:?}"),
    };
    let (_, packet) = client.generate_payload_packet(b"confirm").unwrap();
    assert!(matches!(
        server.process_packet(0, client_addr(), packet),
        ServerResult::Payload { .. }
    ));

    assert_eq!(server.process_packet(0, client_addr(), &mut late_response), ServerResult::None);
}
