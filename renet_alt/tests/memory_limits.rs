//! Tests that a malicious client cannot make the server use much more memory than its channel limits.

use renet_alt::{ConnectionConfig, DefaultChannel, RenetServer};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    time::Duration,
};

/// Counts the memory allocated by each thread, so tests can run in parallel.
struct CountingAllocator;

thread_local! {
    static ALLOCATED: Cell<isize> = const { Cell::new(0) };
}

fn count(bytes: isize) {
    let _ = ALLOCATED.try_with(|allocated| allocated.set(allocated.get() + bytes));
}

// SAFETY: forwards to the system allocator.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const CLIENT_ID: u64 = 1;
const MIB: usize = 1024 * 1024;
/// Limit of each channel in the default configuration.
const CHANNEL_LIMIT: usize = 5 * MIB;
/// Twice the channel limit, which leaves room for bookkeeping.
const MAX_ALLOCATED: isize = 2 * CHANNEL_LIMIT as isize;

fn allocated() -> isize {
    ALLOCATED.with(Cell::get)
}

fn new_server() -> RenetServer {
    let mut server = RenetServer::new(ConnectionConfig::test());
    server.add_connection(CLIENT_ID, false);
    server
}

fn put_varint(packet: &mut Vec<u8>, value: u64) {
    assert!(value < 1 << 30);
    packet.extend((value as u32 | 0x8000_0000).to_be_bytes());
}

/// First slice of an unreliable message.
fn unreliable_slice(message_id: u64, num_slices: usize) -> Vec<u8> {
    const SLICE_SIZE: usize = 1200;
    let mut packet = vec![3, DefaultChannel::Unreliable.into()];
    put_varint(&mut packet, message_id);
    put_varint(&mut packet, 0);
    put_varint(&mut packet, num_slices as u64);
    put_varint(&mut packet, SLICE_SIZE as u64);
    packet.resize(packet.len() + SLICE_SIZE, 0);
    packet
}

fn small_reliable(sequence: u64, channel: DefaultChannel, first_id: u64, num_messages: u16, message: &[u8]) -> Vec<u8> {
    let mut packet = vec![0];
    put_varint(&mut packet, sequence);
    packet.push(channel.into());
    packet.extend(num_messages.to_be_bytes());
    for id in first_id..first_id + num_messages as u64 {
        put_varint(&mut packet, id);
        put_varint(&mut packet, message.len() as u64);
        packet.extend(message);
    }
    packet
}

/// Each round keeps the buffers of earlier rounds in use with small messages, so a large message needs a new buffer.
#[test]
fn expired_slices_do_not_retain_memory() {
    let mut server = new_server();
    let before = allocated();
    let mut message_id = 0;
    for round in 0..20 {
        let mut slices = vec![2; round];
        slices.push((CHANNEL_LIMIT - round * 2400) / 1200);
        for num_slices in slices {
            server
                .process_packet_from(&unreliable_slice(message_id, num_slices), CLIENT_ID)
                .unwrap();
            message_id += 1;
        }
        server.update(Duration::from_secs(4));
    }
    let used = allocated() - before;
    assert!(used < MAX_ALLOCATED, "{} MiB allocated", used / MIB as isize);
}

/// Never sends message 0, so the server must remember the later messages.
fn send_empty_messages(channel: fn() -> DefaultChannel) {
    const MESSAGES_PER_PACKET: u16 = 150;
    let mut server = new_server();
    let before = allocated();
    for sequence in 0..8_000 {
        let first_id = 1 + sequence * MESSAGES_PER_PACKET as u64;
        let packet = small_reliable(sequence, channel(), first_id, MESSAGES_PER_PACKET, &[]);
        server.process_packet_from(&packet, CLIENT_ID).unwrap();
        while server.receive_message(CLIENT_ID, channel()).is_some() {}
    }
    // Rejecting the client is also a valid way to limit its memory.
    let used = allocated() - before;
    assert!(used < MAX_ALLOCATED, "{} MiB allocated", used / MIB as isize);
}

#[test]
fn empty_unordered_messages_use_limited_memory() {
    send_empty_messages(|| DefaultChannel::ReliableUnordered);
}

#[test]
fn empty_ordered_messages_use_limited_memory() {
    send_empty_messages(|| DefaultChannel::ReliableOrdered);
}

/// The server does not read any message.
#[test]
fn empty_unreliable_messages_use_limited_memory() {
    const MESSAGES_PER_PACKET: u16 = 1000;
    let mut packet = vec![1, DefaultChannel::Unreliable.into()];
    packet.extend(MESSAGES_PER_PACKET.to_be_bytes());
    packet.resize(packet.len() + MESSAGES_PER_PACKET as usize, 0);

    let mut server = new_server();
    let before = allocated();
    for _ in 0..1_000 {
        server.process_packet_from(&packet, CLIENT_ID).unwrap();
    }
    let used = allocated() - before;
    assert!(server.is_connected(CLIENT_ID));
    assert!(used < MAX_ALLOCATED, "{} MiB allocated", used / MIB as isize);
}

/// Each slice reserves memory for a whole slice, even if its message is smaller.
#[test]
fn small_sliced_messages_do_not_retain_slices() {
    let mut server = new_server();
    let before = allocated();
    for sequence in 0..20_000 {
        let mut packet = vec![2];
        put_varint(&mut packet, sequence);
        packet.push(DefaultChannel::ReliableOrdered.into());
        put_varint(&mut packet, sequence + 1); // message id
        packet.extend([0, 1, 1, 1]); // slice index, number of slices, size, content
        server.process_packet_from(&packet, CLIENT_ID).unwrap();
    }
    let used = allocated() - before;
    assert!(server.is_connected(CLIENT_ID));
    assert!(used < MAX_ALLOCATED, "{} MiB allocated", used / MIB as isize);
}

/// The rest of each packet is ignored, but must not stay in memory with its message.
#[test]
fn small_messages_do_not_retain_their_packets() {
    let mut server = new_server();
    let before = allocated();
    for sequence in 0..20_000 {
        let mut packet = small_reliable(sequence, DefaultChannel::ReliableOrdered, sequence + 1, 1, &[1]);
        packet.resize(1300, 0);
        server.process_packet_from(&packet, CLIENT_ID).unwrap();
    }
    let used = allocated() - before;
    assert!(used < MAX_ALLOCATED, "{} MiB allocated", used / MIB as isize);
}
