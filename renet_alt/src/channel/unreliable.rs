use std::{
    collections::{BTreeMap, VecDeque},
    time::Duration,
};

use bytes::Bytes;

use crate::{
    channel::{SliceConstructor, max_received_messages, slice_constructor::SliceConstructorCache},
    error::ChannelError,
    packet::{Packet, SLICE_SIZE, Slice},
};

#[derive(Debug)]
pub struct SendChannelUnreliable {
    channel_id: u8,
    unreliable_messages: VecDeque<Bytes>,
    sliced_message_id: u64,
    /// Next slice to send of the first queued message. Only used if `ordered_reliable_substrate` is set, otherwise all
    /// slices of a message are sent in the same tick.
    next_slice: usize,
    max_memory_usage_bytes: usize,
    memory_usage_bytes: usize,
    // If the underlying networking substrate is ordered-reliable (e.g. WebSockets), then renet_alt
    // can use unreliable channels to avoid redundant message acking. This setting ensures
    // unreliable channels will behave like reliable channels by not dropping messages when
    // there are too many bytes to send in one tick. Large messages are sent across multiple ticks.
    ordered_reliable_substrate: bool,
    // ----- Scratch space -----
    // Drained after use
    packets_to_send: Vec<Packet>,
    // Internal vecs are popped and pushed and cleared on push
    small_messages_cache: Vec<Vec<Bytes>>,
}

#[derive(Debug)]
pub struct ReceiveChannelUnreliable {
    channel_id: u8,
    messages: VecDeque<Bytes>,
    slices: BTreeMap<u64, SliceConstructor>,
    slices_last_received: BTreeMap<u64, Duration>,
    max_memory_usage_bytes: usize,
    memory_usage_bytes: usize,
    max_messages: usize,
    // See `SendChannelUnreliable`. Messages must not be dropped if this is set.
    ordered_reliable_substrate: bool,
    // ----- Scratch space -----
    slice_cache: SliceConstructorCache,
}

impl SendChannelUnreliable {
    pub fn new(channel_id: u8, max_memory_usage_bytes: usize, ordered_reliable_substrate: bool) -> Self {
        Self {
            channel_id,
            unreliable_messages: VecDeque::new(),
            sliced_message_id: 0,
            next_slice: 0,
            max_memory_usage_bytes,
            memory_usage_bytes: 0,
            ordered_reliable_substrate,
            packets_to_send: Vec::new(),
            small_messages_cache: Vec::new(),
        }
    }

    pub fn has_ordered_reliable_substrate(&self) -> bool {
        self.ordered_reliable_substrate
    }

    pub fn can_send_message(&self, size_bytes: usize) -> bool {
        size_bytes + self.memory_usage_bytes <= self.max_memory_usage_bytes
    }

    pub fn available_memory(&self) -> usize {
        self.max_memory_usage_bytes - self.memory_usage_bytes
    }

    pub fn get_packets_to_send(&mut self, available_bytes: &mut u64) -> &[Packet] {
        self.small_messages_cache
            .extend(self.packets_to_send.drain(..).filter_map(|p| match p {
                Packet::SmallUnreliable { mut messages, .. } => {
                    messages.clear();
                    Some(messages)
                }
                _ => None,
            }));
        let mut small_messages = self.small_messages_cache.pop().unwrap_or_default();
        let mut small_messages_bytes = 0;

        while let Some(message) = self.unreliable_messages.pop_front() {
            let is_sliced = message.len() > SLICE_SIZE;
            // On an ordered substrate only the next slice needs to fit, the remaining slices can be sent in later ticks.
            let required_bytes = if self.ordered_reliable_substrate && is_sliced {
                message.len().min((self.next_slice + 1) * SLICE_SIZE) - self.next_slice * SLICE_SIZE
            } else {
                message.len()
            };
            if *available_bytes < required_bytes as u64 {
                if self.ordered_reliable_substrate {
                    // Stop sending messages so their order is maintained.
                    self.unreliable_messages.push_front(message);
                    break;
                }
                // Drop message, no available bytes to send.
                self.memory_usage_bytes -= message.len();
                continue;
            }

            if is_sliced {
                if self.ordered_reliable_substrate && !small_messages.is_empty() {
                    // Small messages queued before this one must also be sent before it.
                    self.packets_to_send.push(Packet::SmallUnreliable {
                        channel_id: self.channel_id,
                        messages: std::mem::replace(&mut small_messages, self.small_messages_cache.pop().unwrap_or_default()),
                    });
                    small_messages_bytes = 0;
                }

                let num_slices = message.len().div_ceil(SLICE_SIZE);
                while self.next_slice < num_slices {
                    let slice_index = self.next_slice;
                    let start = slice_index * SLICE_SIZE;
                    let end = message.len().min(start + SLICE_SIZE);
                    if *available_bytes < (end - start) as u64 {
                        break;
                    }
                    *available_bytes -= (end - start) as u64;
                    let payload = message.slice(start..end);

                    let slice = Slice {
                        message_id: self.sliced_message_id,
                        slice_index,
                        num_slices,
                        payload,
                    };

                    self.packets_to_send.push(Packet::UnreliableSlice {
                        channel_id: self.channel_id,
                        slice,
                    });
                    self.next_slice += 1;
                }

                if self.next_slice < num_slices {
                    // Continue with the remaining slices in the next tick.
                    self.unreliable_messages.push_front(message);
                    break;
                }

                self.memory_usage_bytes -= message.len();
                self.next_slice = 0;
                self.sliced_message_id += 1;
            } else {
                *available_bytes -= message.len() as u64;
                self.memory_usage_bytes -= message.len();
                let serialized_size = message.len() + octets::varint_len(message.len() as u64);
                if small_messages_bytes + serialized_size > SLICE_SIZE {
                    self.packets_to_send.push(Packet::SmallUnreliable {
                        channel_id: self.channel_id,
                        messages: std::mem::replace(&mut small_messages, self.small_messages_cache.pop().unwrap_or_default()),
                    });
                    small_messages_bytes = 0;
                }

                small_messages_bytes += serialized_size;
                small_messages.push(message);
            }
        }

        // Generate final packet for remaining small messages
        if !small_messages.is_empty() {
            self.packets_to_send.push(Packet::SmallUnreliable {
                channel_id: self.channel_id,
                messages: std::mem::take(&mut small_messages),
            });
        } else if small_messages.capacity() > 0 && self.small_messages_cache.len() < 1_000 {
            self.small_messages_cache.push(small_messages);
        }

        &self.packets_to_send
    }

    pub fn send_message(&mut self, message: Bytes) {
        if self.memory_usage_bytes + message.len() > self.max_memory_usage_bytes {
            log::warn!(
                "dropped unreliable message sent because channel {} is memory limited",
                self.channel_id
            );
            return;
        }

        let num_fragments = message.len() / SLICE_SIZE;
        if num_fragments > 20 && !self.ordered_reliable_substrate {
            log::warn!(
                "Sending an unreliable message with {num_fragments} fragments, messages with this many fragments are susceptible to packet loss. \
                Consider breaking your message into smaller ones or using a reliable channel"
            );
        }

        self.memory_usage_bytes += message.len();
        self.unreliable_messages.push_back(message);
    }
}

impl ReceiveChannelUnreliable {
    pub fn new(channel_id: u8, max_memory_usage_bytes: usize) -> Self {
        Self {
            channel_id,
            slices: BTreeMap::new(),
            slices_last_received: BTreeMap::new(),
            messages: VecDeque::new(),
            memory_usage_bytes: 0,
            max_memory_usage_bytes,
            max_messages: max_received_messages(max_memory_usage_bytes),
            ordered_reliable_substrate: false,
            slice_cache: SliceConstructorCache::default(),
        }
    }

    pub fn with_ordered_reliable_substrate(mut self, ordered_reliable_substrate: bool) -> Self {
        self.ordered_reliable_substrate = ordered_reliable_substrate;
        self
    }

    pub fn process_message(&mut self, message: Bytes) -> Result<(), ChannelError> {
        if self.messages.len() >= self.max_messages || self.memory_usage_bytes + message.len() > self.max_memory_usage_bytes {
            if self.ordered_reliable_substrate {
                return Err(ChannelError::ReliableChannelMaxMemoryReached);
            }
            log::warn!(
                "dropped unreliable message received because channel {} is memory limited",
                self.channel_id
            );
            return Ok(());
        }

        self.memory_usage_bytes += message.len();
        self.messages.push_back(message);
        Ok(())
    }

    pub fn process_slice(&mut self, slice: Slice, current_time: Duration) -> Result<(), ChannelError> {
        if self
            .slices
            .get(&slice.message_id)
            .is_some_and(|constructor| constructor.num_slices != slice.num_slices)
        {
            return Err(ChannelError::InvalidSliceMessage);
        }

        if !self.slices.contains_key(&slice.message_id) {
            let message_len = slice.num_slices * SLICE_SIZE;
            if self.memory_usage_bytes + message_len > self.max_memory_usage_bytes {
                if self.ordered_reliable_substrate {
                    return Err(ChannelError::ReliableChannelMaxMemoryReached);
                }
                log::warn!(
                    "dropped unreliable slice message received because channel {} is memory limited",
                    self.channel_id
                );
                return Ok(());
            }

            self.memory_usage_bytes += message_len;
        }

        let slice_constructor = self
            .slices
            .entry(slice.message_id)
            .or_insert_with(|| SliceConstructor::new(slice.message_id, slice.num_slices, &mut self.slice_cache));

        if let Some(message) = slice_constructor.process_slice(slice.slice_index, &slice.payload)? {
            self.slice_cache.try_recover(self.slices.remove(&slice.message_id));
            self.slices_last_received.remove(&slice.message_id);
            self.memory_usage_bytes -= slice.num_slices * SLICE_SIZE;
            self.process_message(message)?;
        } else {
            self.slices_last_received.insert(slice.message_id, current_time);
        }

        Ok(())
    }

    pub fn discard_incomplete_old_slices(&mut self, current_time: Duration) {
        if self.ordered_reliable_substrate {
            // The remaining slices will arrive eventually, they may be delayed by the sender's byte budget.
            return;
        }

        let mut lost_messages: Vec<u64> = Vec::new();
        for (&message_id, last_received) in self.slices_last_received.iter() {
            const DISCARD_AFTER: Duration = Duration::from_secs(3);
            if current_time - *last_received >= DISCARD_AFTER {
                lost_messages.push(message_id);
            }
        }

        for message_id in lost_messages.iter() {
            self.slices_last_received.remove(message_id);
            let slice = self.slices.remove(message_id).expect("discarded slice should exist");
            self.memory_usage_bytes -= slice.num_slices * SLICE_SIZE;
            self.slice_cache.try_recover(Some(slice));
        }
    }

    pub fn receive_message(&mut self) -> Option<Bytes> {
        if let Some(message) = self.messages.pop_front() {
            self.memory_usage_bytes -= message.len();
            return Some(message);
        };

        None
    }
}

#[cfg(test)]
mod tests {
    use octets::OctetsMut;

    use super::*;

    #[test]
    fn small_packet() {
        let max_memory: usize = 10000;
        let mut available_bytes = u64::MAX;
        let mut recv = ReceiveChannelUnreliable::new(0, max_memory);
        let mut send = SendChannelUnreliable::new(0, max_memory, false);

        let message1 = vec![1, 2, 3];
        let message2 = vec![3, 4, 5];

        send.send_message(message1.clone().into());
        send.send_message(message2.clone().into());

        let packets = send.get_packets_to_send(&mut available_bytes);
        for packet in packets {
            let Packet::SmallUnreliable { messages, .. } = packet else {
                unreachable!();
            };
            for message in messages {
                recv.process_message(message.clone()).unwrap();
            }
        }

        let new_message1 = recv.receive_message().unwrap();
        let new_message2 = recv.receive_message().unwrap();
        assert!(recv.receive_message().is_none());

        assert_eq!(message1, new_message1);
        assert_eq!(message2, new_message2);

        let packets = send.get_packets_to_send(&mut available_bytes);
        assert!(packets.is_empty());
    }

    #[test]
    fn slice_packet() {
        let max_memory: usize = 10000;
        let mut available_bytes = u64::MAX;
        let current_time = Duration::ZERO;
        let mut recv = ReceiveChannelUnreliable::new(0, max_memory);
        let mut send = SendChannelUnreliable::new(0, max_memory, false);

        let message = vec![5; SLICE_SIZE * 3];

        send.send_message(message.clone().into());

        let packets = send.get_packets_to_send(&mut available_bytes);
        for packet in packets {
            let Packet::UnreliableSlice { slice, .. } = packet else {
                unreachable!();
            };
            recv.process_slice(slice.clone(), current_time).unwrap();
        }

        let new_message = recv.receive_message().unwrap();
        assert!(recv.receive_message().is_none());

        assert_eq!(message, new_message);

        let packets = send.get_packets_to_send(&mut available_bytes);
        assert!(packets.is_empty());
    }

    #[test]
    fn max_memory() {
        let mut available_bytes = u64::MAX;
        let mut recv = ReceiveChannelUnreliable::new(0, 50);
        let mut send = SendChannelUnreliable::new(0, 40, false);

        let message = vec![5; 50];

        send.send_message(message.clone().into());
        send.send_message(message.into());

        let packets = send.get_packets_to_send(&mut available_bytes);
        for packet in packets {
            let Packet::SmallUnreliable { messages, .. } = packet else {
                unreachable!();
            };

            // Second message was dropped
            assert_eq!(messages.len(), 1);
            for message in messages {
                recv.process_message(message.clone()).unwrap();
            }
        }

        // The processed message was dropped because there was no memory available
        assert!(recv.receive_message().is_none());
    }

    #[test]
    fn available_bytes() {
        let mut send = SendChannelUnreliable::new(0, usize::MAX, false);

        let message: Bytes = vec![0u8; 100].into();
        send.send_message(message.clone());

        // No available bytes
        let mut available_bytes: u64 = 50;
        let packets = send.get_packets_to_send(&mut available_bytes);
        assert_eq!(packets.len(), 0);

        // Available space but message was dropped
        let mut available_bytes: u64 = u64::MAX;
        let packets = send.get_packets_to_send(&mut available_bytes);
        assert_eq!(packets.len(), 0);

        send.send_message(message.clone());
        send.send_message(message);

        // Space for 1 message
        let mut available_bytes: u64 = 100;
        let packets = send.get_packets_to_send(&mut available_bytes);
        assert_eq!(packets.len(), 1);

        // Second message was dropped
        let mut available_bytes: u64 = u64::MAX;
        let packets = send.get_packets_to_send(&mut available_bytes);
        assert_eq!(packets.len(), 0);
    }

    #[test]
    fn ordered_substrate_keeps_overflow_messages_in_order() {
        let mut send = SendChannelUnreliable::new(0, 100, true);
        for value in [1, 2, 3] {
            send.send_message(Bytes::from(vec![value]));
        }

        let mut available_bytes = 1;
        {
            let packets = send.get_packets_to_send(&mut available_bytes);
            assert_eq!(packets.len(), 1);
        }

        let mut available_bytes = 10;
        let packets = send.get_packets_to_send(&mut available_bytes);
        let Packet::SmallUnreliable { messages, .. } = &packets[0] else {
            unreachable!();
        };
        assert_eq!(messages, &vec![Bytes::from_static(&[2]), Bytes::from_static(&[3])]);
    }

    #[test]
    fn small_packet_max_size() {
        let mut available_bytes = u64::MAX;
        let mut send = SendChannelUnreliable::new(0, usize::MAX, false);

        // 4 bytes
        let message: Bytes = vec![0, 1, 2, 3].into();

        // (4 + 1) * 400 = 2000 = 2 packets
        for _ in 0..400 {
            send.send_message(message.clone());
        }

        let packets = send.get_packets_to_send(&mut available_bytes);
        assert_eq!(packets.len(), 2);
        let mut buffer = [0u8; 1400];
        for packet in packets {
            let mut oct = OctetsMut::with_slice(&mut buffer);
            let (len, acks_written) = packet.to_bytes(&mut oct, None).unwrap();
            assert!(len < 1300);
            assert!(!acks_written);
        }
    }
}

#[cfg(test)]
mod fragment_count_tests {
    use super::*;

    #[test]
    fn rejects_fragment_count_mismatch_for_existing_message() {
        let mut receive = ReceiveChannelUnreliable::new(0, 10_000);
        let first = Slice {
            message_id: 7,
            slice_index: 0,
            num_slices: 2,
            payload: vec![0; SLICE_SIZE].into(),
        };
        receive.process_slice(first, Duration::ZERO).unwrap();

        let mismatched = Slice {
            message_id: 7,
            slice_index: 1,
            num_slices: 3,
            payload: vec![1; SLICE_SIZE].into(),
        };
        assert_eq!(
            receive.process_slice(mismatched, Duration::from_millis(1)),
            Err(ChannelError::InvalidSliceMessage)
        );
    }
}

#[cfg(test)]
mod expiry_tests {
    use super::*;

    #[test]
    fn reclaims_expired_messages_after_a_recent_earlier_id() {
        let mut receive = ReceiveChannelUnreliable::new(0, 10_000);
        for (message_id, received_at) in [(1, Duration::from_secs(9)), (2, Duration::from_secs(1))] {
            receive
                .process_slice(
                    Slice {
                        message_id,
                        slice_index: 0,
                        num_slices: 2,
                        payload: vec![0; SLICE_SIZE].into(),
                    },
                    received_at,
                )
                .unwrap();
        }

        receive.discard_incomplete_old_slices(Duration::from_secs(10));

        assert!(!receive.slices.contains_key(&2));
        assert!(!receive.slices_last_received.contains_key(&2));

        // Only the expired message is discarded, and its reserved memory is released.
        assert!(receive.slices.contains_key(&1));
        assert!(receive.slices_last_received.contains_key(&1));
        assert_eq!(receive.memory_usage_bytes, 2 * SLICE_SIZE);
    }
}
