//! A server and a client exchange packets that the fuzzer drops, repeats, changes and forges.
#![no_main]

use std::{net::SocketAddr, time::Duration};

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use renetcode_alt::{
    ClientAuthentication, ConnectToken, NetcodeClient, NetcodeServer, Packet, ServerAuthentication, ServerConfig, ServerResult,
    ServerSocketConfig,
};

const PROTOCOL_ID: u64 = 7;
const PRIVATE_KEY: [u8; 32] = [1; 32];

#[derive(Debug, Arbitrary)]
enum Forged<'a> {
    Denied([u8; 8]),
    Challenge([u8; 8], u64, [u8; 300]),
    Response(u64, [u8; 300]),
    KeepAlive(u32, u32),
    Payload(&'a [u8]),
    Disconnect,
}

#[derive(Debug, Arbitrary)]
enum Op<'a> {
    /// Delivers the last packet of the client to the server, possibly changed.
    ToServer { other_addr: bool, change: Option<(u16, u8)>, truncate: Option<u16> },
    /// Delivers the last packet of the server to the client, possibly changed.
    ToClient { change: Option<(u16, u8)>, truncate: Option<u16> },
    RawToServer(&'a [u8]),
    RawToClient(&'a [u8]),
    /// Unencrypted packets can be forged without knowing the keys of the connection.
    ForgeToServer(u64, Forged<'a>),
    ForgeToClient(u64, Forged<'a>),
    ClientPayload(&'a [u8]),
    ServerPayload(&'a [u8]),
    Update(u16),
    ClientDisconnect,
    ServerDisconnect,
}

fn payload_of(result: ServerResult) -> Option<Vec<u8>> {
    match result {
        ServerResult::ConnectionAccepted { payload, .. }
        | ServerResult::PacketToSend { payload, .. }
        | ServerResult::ClientConnected { payload, .. } => Some(payload.to_vec()),
        ServerResult::ConnectionDenied { payload, .. } | ServerResult::ClientDisconnected { payload, .. } => payload.map(|p| p.to_vec()),
        ServerResult::None | ServerResult::Error { .. } | ServerResult::Payload { .. } => None,
    }
}

fn changed(packet: &[u8], change: Option<(u16, u8)>, truncate: Option<u16>) -> Vec<u8> {
    let mut packet = packet.to_vec();
    if let Some((index, byte)) = change
        && !packet.is_empty()
    {
        let index = index as usize % packet.len();
        packet[index] ^= byte;
    }
    if let Some(len) = truncate {
        packet.truncate(len as usize);
    }
    packet
}

fn forge(sequence: u64, forged: Forged) -> Option<Vec<u8>> {
    let packet = match forged {
        Forged::Denied(server_nonce) => Packet::ConnectionDenied { server_nonce },
        Forged::Challenge(server_nonce, token_sequence, token_data) => Packet::Challenge {
            server_nonce,
            token_sequence,
            token_data,
        },
        Forged::Response(token_sequence, token_data) => Packet::Response {
            token_sequence,
            token_data,
        },
        Forged::KeepAlive(client_index, max_clients) => Packet::KeepAlive { client_index, max_clients },
        Forged::Payload(payload) => Packet::Payload(payload),
        Forged::Disconnect => Packet::Disconnect,
    };
    let mut buffer = [0; 1400];
    let len = packet.encode(&mut buffer, PROTOCOL_ID, Some((sequence, &[0; 32])), false).ok()?;
    Some(buffer[..len].to_vec())
}

fuzz_target!(|input: (bool, Vec<Op>)| {
    let (encrypted, ops) = input;
    let server_addr: SocketAddr = "127.0.0.1:5000".parse().unwrap();
    let client_addr: SocketAddr = "127.0.0.1:3000".parse().unwrap();
    let other_addr: SocketAddr = "127.0.0.1:3001".parse().unwrap();

    let mut server = NetcodeServer::new(ServerConfig {
        current_time: Duration::ZERO,
        max_token_lifetime: 300,
        max_clients: 2,
        protocol_id: PROTOCOL_ID,
        sockets: vec![ServerSocketConfig {
            needs_encryption: encrypted,
            public_addresses: vec![server_addr],
        }],
        authentication: ServerAuthentication::Secure { private_key: PRIVATE_KEY },
    });
    let connect_token = ConnectToken::generate(Duration::ZERO, PROTOCOL_ID, 300, 1, 5, 0, vec![server_addr], None, &PRIVATE_KEY).unwrap();
    let mut client = NetcodeClient::new(Duration::ZERO, ClientAuthentication::Secure { connect_token })
        .unwrap()
        .set_encryption_policy(encrypted);

    let mut to_server = client.generate_ping().map(|(packet, _)| packet.to_vec()).unwrap_or_default();
    let mut to_client = Vec::new();

    for op in ops.into_iter().take(256) {
        match op {
            Op::ToServer { other_addr: other, change, truncate } => {
                let mut packet = changed(&to_server, change, truncate);
                let addr = if other { other_addr } else { client_addr };
                if let Some(reply) = payload_of(server.process_packet(0, addr, &mut packet)) {
                    to_client = reply;
                }
            }
            Op::ToClient { change, truncate } => {
                let mut packet = changed(&to_client, change, truncate);
                client.process_packet(&mut packet);
            }
            Op::RawToServer(data) => {
                let mut packet = data.to_vec();
                if let Some(reply) = payload_of(server.process_packet(0, client_addr, &mut packet)) {
                    to_client = reply;
                }
            }
            Op::RawToClient(data) => {
                client.process_packet(&mut data.to_vec());
            }
            Op::ForgeToServer(sequence, forged) => {
                if let Some(mut packet) = forge(sequence, forged)
                    && let Some(reply) = payload_of(server.process_packet(0, client_addr, &mut packet))
                {
                    to_client = reply;
                }
            }
            Op::ForgeToClient(sequence, forged) => {
                if let Some(mut packet) = forge(sequence, forged) {
                    client.process_packet(&mut packet);
                }
            }
            Op::ClientPayload(data) => {
                if let Ok((_, packet)) = client.generate_payload_packet(data) {
                    to_server = packet.to_vec();
                }
            }
            Op::ServerPayload(data) => {
                for (slot, client_id) in server.clients_id_with_slots() {
                    if let Ok((_, _, packet)) = server.generate_payload_packet(slot, client_id, data) {
                        to_client = packet.to_vec();
                    }
                }
            }
            Op::Update(millis) => {
                let duration = Duration::from_millis(millis.into());
                server.update(duration);
                for (slot, client_id) in server.clients_id_with_slots() {
                    if let Some(packet) = payload_of(server.update_client(slot, client_id)) {
                        to_client = packet;
                    }
                }
                client.update(duration);
                if let Some((packet, _)) = client.generate_ping() {
                    to_server = packet.to_vec();
                }
            }
            Op::ClientDisconnect => {
                if let Ok(Some((_, packet))) = client.disconnect() {
                    to_server = packet.to_vec();
                }
            }
            Op::ServerDisconnect => {
                if let Some(packet) = payload_of(server.disconnect(1)) {
                    to_client = packet;
                }
            }
        }
    }
});
