#![no_main]

use libfuzzer_sys::fuzz_target;
use renet_alt::{ConnectionConfig, RenetClient};

fuzz_target!(|data: &[u8]| {
    let mut connection = RenetClient::new(ConnectionConfig::test(), false);
    connection.process_packet(data);
});
