//! Tests that packet keys are never shared by two connection attempts, and that connect tokens are single-use.

use renetcode_alt::{
    ClientAuthentication, ConnectToken, DisconnectReason, NetcodeClient, NetcodeError, NetcodeServer, ServerAuthentication, ServerConfig,
    ServerResult, ServerSocketConfig,
};
use std::{net::SocketAddr, time::Duration};

const KEY: &[u8; 32] = b"an example very very secret key.";
const PROTOCOL_ID: u64 = 7;
const CLIENT_ID: u64 = 4;
const TIMEOUT: Duration = Duration::from_secs(5);
const RESEND: Duration = Duration::from_millis(300);

fn client_addr() -> SocketAddr {
    "127.0.0.1:3000".parse().unwrap()
}

fn server_addr(index: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 5000 + index))
}

fn new_server_with(index: u16, max_clients: usize, needs_encryption: bool) -> NetcodeServer {
    NetcodeServer::new(ServerConfig {
        current_time: Duration::ZERO,
        max_token_lifetime: 30,
        max_clients,
        protocol_id: PROTOCOL_ID,
        sockets: vec![ServerSocketConfig {
            needs_encryption,
            public_addresses: vec![server_addr(index)],
        }],
        authentication: ServerAuthentication::Secure { private_key: *KEY },
    })
}

fn new_server(index: u16) -> NetcodeServer {
    new_server_with(index, 16, true)
}

fn new_token(client_id: u64, servers: &[u16]) -> ConnectToken {
    let addresses = servers.iter().map(|&index| server_addr(index)).collect();
    let timeout = TIMEOUT.as_secs() as i32;
    ConnectToken::generate(Duration::ZERO, PROTOCOL_ID, 30, client_id, timeout, 0, addresses, None, KEY).unwrap()
}

fn new_client(connect_token: &ConnectToken) -> NetcodeClient {
    let connect_token = connect_token.clone();
    NetcodeClient::new(Duration::ZERO, ClientAuthentication::Secure { connect_token }).unwrap()
}

fn next_packet(client: &mut NetcodeClient) -> Vec<u8> {
    client.update(RESEND);
    client.generate_ping().unwrap().0.to_vec()
}

/// Returns the server's challenge.
fn send_request(server: &mut NetcodeServer, request: &[u8]) -> Vec<u8> {
    match server.process_packet(0, client_addr(), &mut request.to_vec()) {
        ServerResult::ConnectionAccepted { payload, .. } => payload.to_vec(),
        other => panic!("expected ConnectionAccepted, got {other:?}"),
    }
}

/// Returns the server's keepalive.
fn send_response(server: &mut NetcodeServer, response: &[u8]) -> Vec<u8> {
    match server.process_packet(0, client_addr(), &mut response.to_vec()) {
        ServerResult::ClientConnected { payload, .. } => payload.to_vec(),
        other => panic!("expected ClientConnected, got {other:?}"),
    }
}

/// Returns the payload of the server's denial.
fn assert_denied(result: ServerResult) -> Option<Vec<u8>> {
    match result {
        ServerResult::ConnectionDenied { payload, .. } => payload.map(|payload| payload.to_vec()),
        other => panic!("expected ConnectionDenied, got {other:?}"),
    }
}

fn connect(server: &mut NetcodeServer, client: &mut NetcodeClient) {
    let mut challenge = send_request(server, &next_packet(client));
    client.process_packet(&mut challenge);
    let mut keepalive = send_response(server, &next_packet(client));
    client.process_packet(&mut keepalive);
    assert!(client.is_connected());
}

fn assert_exchanges_payloads(server: &mut NetcodeServer, client: &mut NetcodeClient) {
    let (_, packet) = client.generate_payload_packet(b"from client").unwrap();
    assert_eq!(
        server.process_packet(0, client_addr(), packet),
        ServerResult::Payload {
            client_id: CLIENT_ID,
            payload: b"from client"
        }
    );
    let (_, _, packet) = server.generate_payload_packet(0, CLIENT_ID, b"from server").unwrap();
    assert_eq!(client.process_packet(packet), Some(&b"from server"[..]));
}

/// With shared keys, equal payloads with equal sequences are encrypted to equal packets.
#[test]
fn servers_and_clients_sharing_a_token_do_not_share_keys() {
    let token = new_token(CLIENT_ID, &[0, 1]);
    let mut packets = [0, 1].map(|index| {
        let mut server = new_server(index);
        let mut client = new_client(&token);
        connect(&mut server, &mut client);
        let from_client = client.generate_payload_packet(&[0; 64]).unwrap().1.to_vec();
        let from_server = server.generate_payload_packet(0, CLIENT_ID, &[0; 64]).unwrap().2.to_vec();
        (client, from_client, from_server)
    });

    let [first, second] = &mut packets;
    // The packets have the same prefix and sequence.
    assert_eq!(first.1[..2], second.1[..2]);
    assert_eq!(first.2[..2], second.2[..2]);
    assert_ne!(first.1, second.1);
    assert_ne!(first.2, second.2);

    // Packets of one connection are rejected by the other.
    assert_eq!(second.0.process_packet(&mut first.2.clone()), None);
    assert!(first.0.process_packet(&mut first.2).is_some());
}

#[test]
fn token_cannot_be_used_by_a_second_attempt_during_the_handshake() {
    let mut server = new_server(0);
    let token = new_token(CLIENT_ID, &[0]);
    let mut client = new_client(&token);
    let mut challenge = send_request(&mut server, &next_packet(&mut client));

    // The same address starts over with the same token.
    let mut retry = new_client(&token);
    let mut request = next_packet(&mut retry);
    assert_eq!(assert_denied(server.process_packet(0, client_addr(), &mut request)), None);

    // The first attempt is not affected.
    client.process_packet(&mut challenge);
    let mut keepalive = send_response(&mut server, &next_packet(&mut client));
    client.process_packet(&mut keepalive);
    assert_exchanges_payloads(&mut server, &mut client);
}

#[test]
fn repeated_requests_continue_the_same_attempt() {
    let mut server = new_server(0);
    let mut client = new_client(&new_token(CLIENT_ID, &[0]));
    let request = next_packet(&mut client);
    let mut first_challenge = send_request(&mut server, &request);
    let second_challenge = send_request(&mut server, &next_packet(&mut client));
    assert_ne!(first_challenge, second_challenge);

    // The client can answer any of the challenges.
    client.process_packet(&mut first_challenge);
    let mut keepalive = send_response(&mut server, &next_packet(&mut client));
    client.process_packet(&mut second_challenge.clone());
    client.process_packet(&mut keepalive);
    assert_exchanges_payloads(&mut server, &mut client);
}

#[test]
fn requests_are_denied_when_the_attempt_takes_too_long() {
    let mut server = new_server(0);
    let mut client = new_client(&new_token(CLIENT_ID, &[0]));
    let request = next_packet(&mut client);
    send_request(&mut server, &request);
    server.update(TIMEOUT);
    send_request(&mut server, &request);
    server.update(Duration::from_millis(1));
    assert_eq!(assert_denied(server.process_packet(0, client_addr(), &mut request.clone())), None);
}

#[test]
fn client_connects_to_next_server_with_new_keys() {
    let mut servers = [new_server(0), new_server(1)];
    let mut client = new_client(&new_token(CLIENT_ID, &[0, 1]));

    // The first server accepts the client and sends payloads, but its keepalive is lost.
    let first_request = next_packet(&mut client);
    let mut challenge = send_request(&mut servers[0], &first_request);
    client.process_packet(&mut challenge);
    send_response(&mut servers[0], &next_packet(&mut client));
    for _ in 0..10 {
        let (_, _, packet) = servers[0].generate_payload_packet(0, CLIENT_ID, &[1]).unwrap();
        assert_eq!(client.process_packet(packet), None);
    }
    client.update(TIMEOUT + RESEND);
    assert_eq!(client.server_addr(), server_addr(1));

    // The client uses a new salt, and ignores the previous challenge.
    let second_request = next_packet(&mut client);
    assert_eq!(first_request.len(), 1086);
    assert_eq!(first_request[..1078], second_request[..1078]);
    assert_ne!(first_request[1078..], second_request[1078..]);
    let mut old_challenge = send_request(&mut new_server(0), &first_request);
    client.process_packet(&mut old_challenge);

    // Sequences from the second server start at zero again.
    let mut challenge = send_request(&mut servers[1], &second_request);
    client.process_packet(&mut challenge);
    let mut keepalive = send_response(&mut servers[1], &next_packet(&mut client));
    client.process_packet(&mut keepalive);
    assert_exchanges_payloads(&mut servers[1], &mut client);
}

#[test]
fn modified_salt_or_nonce_is_rejected() {
    let mut client = new_client(&new_token(CLIENT_ID, &[0]));
    let request = next_packet(&mut client);

    // The server derives other keys if the salt was modified.
    let mut modified_request = request.clone();
    modified_request[1085] ^= 1;
    let mut challenge = send_request(&mut new_server(0), &modified_request);
    client.process_packet(&mut challenge);
    assert_eq!(next_packet(&mut client)[0], 0, "client must still send requests");

    // The nonce is after the prefix byte and 8 bytes of sequence.
    let mut server = new_server(0);
    let mut challenge = send_request(&mut server, &request);
    let mut modified_challenge = challenge.clone();
    modified_challenge[9] ^= 1;
    client.process_packet(&mut modified_challenge);
    assert_eq!(next_packet(&mut client)[0], 0, "client must still send requests");

    client.process_packet(&mut challenge);
    let mut keepalive = send_response(&mut server, &next_packet(&mut client));
    client.process_packet(&mut keepalive);
    assert_exchanges_payloads(&mut server, &mut client);
}

#[test]
fn full_server_denies_client_in_both_handshake_steps() {
    // When requesting.
    let mut server = new_server_with(0, 0, true);
    let mut client = new_client(&new_token(CLIENT_ID, &[0]));
    let request = next_packet(&mut client);
    // The denial is lost once.
    assert_denied(server.process_packet(0, client_addr(), &mut request.clone())).unwrap();
    let denied = assert_denied(server.process_packet(0, client_addr(), &mut request.clone())).unwrap();
    let mut modified = denied.clone();
    modified[9] ^= 1;
    client.process_packet(&mut modified);
    assert!(client.is_connecting());
    client.process_packet(&mut denied.clone());
    assert_eq!(client.disconnect_reason(), Some(DisconnectReason::ConnectionDenied));

    // When responding.
    let mut server = new_server(0);
    let mut client = new_client(&new_token(CLIENT_ID, &[0]));
    let mut challenge = send_request(&mut server, &next_packet(&mut client));
    client.process_packet(&mut challenge);
    server.set_max_clients(0);
    let mut denied = assert_denied(server.process_packet(0, client_addr(), &mut next_packet(&mut client))).unwrap();
    client.process_packet(&mut denied);
    assert_eq!(client.disconnect_reason(), Some(DisconnectReason::ConnectionDenied));
}

#[test]
fn disconnecting_during_the_handshake_ends_the_attempt() {
    let mut server = new_server(0);
    let token = new_token(CLIENT_ID, &[0]);

    // There are no keys to encrypt a disconnect packet before the challenge.
    assert_eq!(new_client(&token).disconnect().unwrap(), None);

    let mut client = new_client(&token);
    let request = next_packet(&mut client);
    let mut challenge = send_request(&mut server, &request);
    client.process_packet(&mut challenge);
    let mut response = next_packet(&mut client);
    let (_, disconnect) = client.disconnect().unwrap().unwrap();
    assert_eq!(server.process_packet(0, client_addr(), disconnect), ServerResult::None);

    // Late packets of the attempt are not accepted anymore.
    assert!(matches!(
        server.process_packet(0, client_addr(), &mut response),
        ServerResult::Error { .. }
    ));
    assert_eq!(assert_denied(server.process_packet(0, client_addr(), &mut request.clone())), None);
    assert_eq!(server.connected_clients(), 0);

    // A new token works immediately.
    let mut client = new_client(&new_token(CLIENT_ID, &[0]));
    connect(&mut server, &mut client);
    assert_exchanges_payloads(&mut server, &mut client);
}

#[test]
fn transports_with_their_own_encryption_can_connect() {
    let mut server = new_server_with(0, 1, false);
    let mut client = new_client(&new_token(CLIENT_ID, &[0])).set_encryption_policy(false);
    connect(&mut server, &mut client);
    assert_exchanges_payloads(&mut server, &mut client);
}

#[test]
fn previous_protocol_version_is_refused() {
    let token = new_token(CLIENT_ID, &[0]);
    let mut bytes = Vec::new();
    token.write(&mut bytes).unwrap();
    assert!(ConnectToken::read(&mut bytes.as_slice()).is_ok());
    let version = bytes.windows(4).position(|bytes| bytes == b"1.a3").unwrap();
    bytes[version + 3] = b'2';
    assert!(matches!(
        ConnectToken::read(&mut bytes.as_slice()),
        Err(NetcodeError::InvalidVersion)
    ));

    let request = next_packet(&mut new_client(&token));
    let mut old_version = request.clone();
    old_version[12] = b'2';
    let old_size = &request[..1078];
    for packet in [&old_version[..], old_size, &[&request[..], &[0]].concat()] {
        let mut server = new_server(0);
        assert!(matches!(
            server.process_packet(0, client_addr(), &mut packet.to_vec()),
            ServerResult::Error { .. }
        ));
    }
}
