#![no_main]

use libfuzzer_sys::fuzz_target;
use renetcode_alt::Packet;

fuzz_target!(|data: &[u8]| {
    let _ = Packet::packet_type_from_buffer(data);
    for encrypted in [true, false] {
        // Unencrypted packets are tagged with the protocol id, which is 0 here.
        let mut buffer = data.to_vec();
        let _ = Packet::decode(&mut buffer, 0, Some(&[0; 32]), None, encrypted);
    }
});
