//! Tests when reliable messages are resent, on simulated links.

use renet_alt::{Bytes, ConnectionConfig, DefaultChannel, RenetClient, RenetServer};
use std::{collections::VecDeque, time::Duration};

const CLIENT_ID: u64 = 1;
const TICK: Duration = Duration::from_millis(16);
const CHANNEL: DefaultChannel = DefaultChannel::ReliableOrdered;
/// Messages sent by the tests contain this, to recognize their packets.
const MARKER: [u8; 16] = *b"resend test data";

struct Link {
    server: RenetServer,
    client: RenetClient,
    now: Duration,
    /// Time that packets take in each direction.
    latency: Duration,
    to_client: VecDeque<(Duration, Vec<u8>)>,
    to_server: VecDeque<(Duration, Vec<u8>)>,
    /// Drops all packets in both directions.
    down: bool,
    /// Packets with a marked message that the server sent.
    marked_packets: usize,
}

impl Link {
    /// Makes a connected pair, which has exchanged enough messages to measure the round trip time.
    fn new(round_trip: Duration) -> Self {
        let mut server = RenetServer::new(ConnectionConfig::test());
        let client = server.new_local_client(CLIENT_ID);
        let mut link = Self {
            server,
            client,
            now: Duration::ZERO,
            latency: round_trip / 2,
            to_client: VecDeque::new(),
            to_server: VecDeque::new(),
            down: false,
            marked_packets: 0,
        };
        for tick in 0..300 {
            if tick % 10 == 0 {
                link.server.send_message(CLIENT_ID, CHANNEL, Bytes::from_static(b"warm up"));
            }
            link.tick();
        }
        while link.client.receive_message(CHANNEL).is_some() {}
        link
    }

    fn tick(&mut self) {
        self.now += TICK;
        self.server.update(TICK);
        self.client.update(TICK);
        while let Some((_, packet)) = self.to_server.pop_front_if(|(at, _)| *at <= self.now) {
            self.server.process_packet_from(&packet, CLIENT_ID).unwrap();
        }
        while let Some((_, packet)) = self.to_client.pop_front_if(|(at, _)| *at <= self.now) {
            self.client.process_packet(&packet);
        }

        let arrival = self.now + self.latency;
        for packet in self.server.get_packets_to_send(CLIENT_ID).unwrap() {
            if packet.windows(MARKER.len()).any(|bytes| bytes == MARKER) {
                self.marked_packets += 1;
            }
            if !self.down {
                self.to_client.push_back((arrival, packet.clone()));
            }
        }
        for packet in self.client.get_packets_to_send() {
            if !self.down {
                self.to_server.push_back((arrival, packet.clone()));
            }
        }
    }

    /// Returns the time until the client receives a message.
    fn wait_for_message(&mut self) -> Duration {
        let start = self.now;
        while self.now - start < Duration::from_secs(5) {
            self.tick();
            if self.client.receive_message(CHANNEL).is_some() {
                return self.now - start;
            }
        }
        panic!("message was not received");
    }
}

#[test]
fn lost_message_is_resent_after_about_a_round_trip() {
    let mut link = Link::new(Duration::from_millis(30));

    link.server.send_message(CLIENT_ID, CHANNEL, Bytes::from_static(&MARKER));
    link.down = true;
    link.tick();
    link.down = false;

    let time = link.wait_for_message();
    assert!(time < Duration::from_millis(200), "{time:?}");
    assert_eq!(link.marked_packets, 2);
}

/// Also covers sliced messages.
#[test]
fn messages_are_not_resent_while_their_acks_are_on_their_way() {
    let mut link = Link::new(Duration::from_millis(500));

    link.server.send_message(CLIENT_ID, CHANNEL, Bytes::from_static(&MARKER));
    link.server
        .send_message(CLIENT_ID, CHANNEL, Bytes::from(MARKER.repeat(1200 * 3 / 16)));
    for _ in 0..100 {
        link.tick();
    }

    assert_eq!(link.marked_packets, 1 + 3);
}

/// Resending after each round trip would flood a link with a short one.
#[test]
fn resends_back_off_while_the_link_is_down() {
    let mut link = Link::new(Duration::from_millis(30));

    link.down = true;
    link.server.send_message(CLIENT_ID, CHANNEL, Bytes::from_static(&MARKER));
    for _ in 0..(3000 / 16) {
        link.tick();
    }
    // The channel's resend time is 300 ms.
    assert!((8..=13).contains(&link.marked_packets), "{}", link.marked_packets);

    link.down = false;
    let time = link.wait_for_message();
    assert!(time < Duration::from_millis(400), "{time:?}");
}
