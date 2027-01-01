#![no_main]

use std::{net::SocketAddr, time::Duration};

use libfuzzer_sys::fuzz_target;
use renetcode_alt::{ClientAuthentication, ConnectToken, NetcodeClient};

// Clients receive connect tokens from a backend, and should not panic if one is malformed.
//
// Random bytes do not get past the version check, so the fuzzer changes a valid token.
fuzz_target!(|edits: Vec<(u16, [u8; 8])>| {
    let server_addr: SocketAddr = "127.0.0.1:5000".parse().unwrap();
    let mut bytes = Vec::new();
    ConnectToken::generate(Duration::ZERO, 7, 300, 1, 5, 0, vec![server_addr], Some(&[0; 256]), &[1; 32])
        .unwrap()
        .write(&mut bytes)
        .unwrap();
    for (offset, value) in edits {
        let offset = offset as usize % bytes.len();
        for (byte, value) in bytes[offset..].iter_mut().zip(value) {
            *byte = value;
        }
    }

    let Ok(connect_token) = ConnectToken::read(&mut bytes.as_slice()) else {
        return;
    };
    let Ok(mut client) = NetcodeClient::new(Duration::ZERO, ClientAuthentication::Secure { connect_token }) else {
        return;
    };
    for _ in 0..40 {
        client.update(Duration::from_secs(20));
        client.generate_ping();
    }
});
