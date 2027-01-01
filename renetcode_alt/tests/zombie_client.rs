use renetcode_alt::{
    ClientAuthentication, ConnectToken, NetcodeClient, NetcodeServer, ServerAuthentication, ServerConfig, ServerResult, ServerSocketConfig,
};
use std::{net::SocketAddr, time::Duration};

const KEY: &[u8; 32] = b"an example very very secret key.";
const PROTOCOL_ID: u64 = 7;
const CLIENT_ID: u64 = 4;
const TIMEOUT_SECONDS: i32 = 5;

fn client_addr() -> SocketAddr {
    "127.0.0.1:3000".parse().unwrap()
}

/// A server with one client connected from `client_addr()`, and the slot it holds.
fn server_with_a_connected_client() -> (NetcodeServer, usize) {
    let (server, slot, _, _) = connect_client();
    (server, slot)
}

/// Returns a server, the slot of its connected client, the client, and the handshake response that the client sent.
fn connect_client() -> (NetcodeServer, usize, NetcodeClient, Vec<u8>) {
    let mut server = NetcodeServer::new(ServerConfig {
        current_time: Duration::ZERO,
        max_token_lifetime: 30,
        max_clients: 16,
        protocol_id: PROTOCOL_ID,
        sockets: vec![ServerSocketConfig::new(vec!["127.0.0.1:5000".parse().unwrap()])],
        authentication: ServerAuthentication::Secure { private_key: *KEY },
    });
    let connect_token = ConnectToken::generate(
        Duration::ZERO,
        PROTOCOL_ID,
        30,
        CLIENT_ID,
        TIMEOUT_SECONDS,
        0,
        server.addresses(0),
        None,
        KEY,
    )
    .unwrap();
    let mut client = NetcodeClient::new(Duration::ZERO, ClientAuthentication::Secure { connect_token }).unwrap();

    client.update(Duration::ZERO);
    let (request, _) = client.generate_ping().unwrap();
    match server.process_packet(0, client_addr(), request) {
        ServerResult::ConnectionAccepted { payload, .. } => client.process_packet(payload),
        other => panic!("expected ConnectionAccepted, got {other:?}"),
    };
    client.update(Duration::ZERO);
    let (response, _) = client.generate_ping().unwrap();
    let sent_response = response.to_vec();
    match server.process_packet(0, client_addr(), response) {
        ServerResult::ClientConnected { payload, .. } => client.process_packet(payload),
        other => panic!("expected ClientConnected, got {other:?}"),
    };
    assert!(server.is_client_connected(CLIENT_ID));
    let slot = server
        .clients_id_with_slots()
        .into_iter()
        .find(|(_, id)| *id == CLIENT_ID)
        .unwrap()
        .0;
    (server, slot, client, sent_response)
}

/// Control: a client that sends nothing is let go after its timeout.
#[test]
fn a_silent_client_times_out() {
    let (mut server, slot) = server_with_a_connected_client();
    for _ in 0..(TIMEOUT_SECONDS + 1) {
        server.update(Duration::from_secs(1));
    }
    assert!(matches!(
        server.update_client(slot, CLIENT_ID),
        ServerResult::ClientDisconnected { .. }
    ));
    assert!(!server.is_client_connected(CLIENT_ID));
}

/// Client sends empty bytes after connecting. The first byte's low four bits are zero,
/// so the packet parses as a connection request.
#[test]
fn unchecked_bytes_keep_a_silent_client_from_timing_out() {
    let (mut server, slot) = server_with_a_connected_client();
    for _ in 0..6 {
        server.update(Duration::from_secs(1));
        let mut forged = [0u8; 1078];
        let _ = server.process_packet(0, client_addr(), &mut forged);
        let _ = server.update_client(slot, CLIENT_ID);
    }
    // Client disconnects after timeout.
    assert!(!server.is_client_connected(CLIENT_ID));
}

/// Handshake responses have no replay protection, so an observer can resend one from the client's address.
#[test]
fn replayed_responses_keep_a_silent_client_from_timing_out() {
    for confirmed in [false, true] {
        let (mut server, slot, mut client, response) = connect_client();
        if confirmed {
            let (_, packet) = client.generate_payload_packet(&[1]).unwrap();
            assert!(matches!(
                server.process_packet(0, client_addr(), packet),
                ServerResult::Payload { .. }
            ));
        }
        for _ in 0..(TIMEOUT_SECONDS + 1) {
            server.update(Duration::from_secs(1));
            let _ = server.process_packet(0, client_addr(), &mut response.clone());
            let _ = server.update_client(slot, CLIENT_ID);
        }
        // Client disconnects after timeout.
        assert!(!server.is_client_connected(CLIENT_ID), "confirmed: {confirmed}");
    }
}

/// Control: payloads and keepalives from the client prevent the timeout.
#[test]
fn an_active_client_does_not_time_out() {
    for send_payloads in [false, true] {
        let (mut server, slot, mut client, _) = connect_client();
        for _ in 0..(3 * TIMEOUT_SECONDS) {
            server.update(Duration::from_secs(1));
            // Keeps the client connected without receiving packets, and lets it send a keepalive.
            client.update(Duration::from_millis(300));
            let packet = match send_payloads {
                true => client.generate_payload_packet(&[1]).unwrap().1,
                false => client.generate_ping().unwrap().0,
            };
            let _ = server.process_packet(0, client_addr(), packet);
            assert_eq!(server.update_client(slot, CLIENT_ID), ServerResult::None);
        }
        assert!(server.is_client_connected(CLIENT_ID));
    }
}
