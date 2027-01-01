use bytes::Bytes;

use crate::{error::ChannelError, packet::SLICE_SIZE};

#[derive(Debug, Clone)]
pub struct SliceConstructor {
    message_id: u64,
    pub num_slices: usize,
    num_received_slices: usize,
    received: Vec<bool>,
    sliced_data: Vec<u8>,
}

impl SliceConstructor {
    pub fn new(message_id: u64, num_slices: usize, cache: &mut SliceConstructorCache) -> Self {
        let mut received = cache.received.pop().unwrap_or_default();
        received.resize(num_slices, false);
        SliceConstructor {
            message_id,
            num_slices,
            num_received_slices: 0,
            received,
            sliced_data: vec![0; num_slices * SLICE_SIZE],
        }
    }

    pub fn process_slice(&mut self, slice_index: usize, bytes: &[u8]) -> Result<Option<Bytes>, ChannelError> {
        if self.num_slices == 0 || slice_index >= self.num_slices {
            return Err(ChannelError::InvalidSliceMessage);
        }
        let is_last_slice = slice_index == self.num_slices - 1;
        if is_last_slice {
            if bytes.len() > SLICE_SIZE {
                log::error!(
                    "Invalid last slice_size for SliceMessage, got {}, expected less than {}.",
                    bytes.len(),
                    SLICE_SIZE,
                );
                return Err(ChannelError::InvalidSliceMessage);
            }
        } else if bytes.len() != SLICE_SIZE {
            log::error!("Invalid slice_size for SliceMessage, got {}, expected {}.", bytes.len(), SLICE_SIZE);
            return Err(ChannelError::InvalidSliceMessage);
        }

        if !self.received[slice_index] {
            self.received[slice_index] = true;
            self.num_received_slices += 1;

            if is_last_slice {
                let len = (self.num_slices - 1) * SLICE_SIZE + bytes.len();
                self.sliced_data.resize(len, 0);
            }

            let start = slice_index * SLICE_SIZE;
            let end = if slice_index == self.num_slices - 1 {
                (self.num_slices - 1) * SLICE_SIZE + bytes.len()
            } else {
                (slice_index + 1) * SLICE_SIZE
            };

            self.sliced_data[start..end].copy_from_slice(bytes);
            log::trace!(
                "Received slice {} from message {}. ({}/{})",
                slice_index,
                self.message_id,
                self.num_received_slices,
                self.num_slices
            );
        }

        if self.num_received_slices == self.num_slices {
            log::trace!("Received all slices for message {}.", self.message_id);
            let mut payload = std::mem::take(&mut self.sliced_data);
            if payload.len() < payload.capacity() / 2 {
                // Only the message size is counted in the memory usage of the channel. This only happens for messages that
                // did not need to be sliced.
                payload.shrink_to_fit();
            }
            return Ok(Some(payload.into()));
        }

        Ok(None)
    }
}

/// Reuses small allocations. Message buffers are not reused, since they are given to the received message, or would use
/// memory that is not counted in the memory usage of the channel.
#[derive(Debug, Default)]
pub struct SliceConstructorCache {
    received: Vec<Vec<bool>>,
}

impl SliceConstructorCache {
    const MAX_CACHED: usize = 16;

    pub fn try_recover(&mut self, maybe_old: Option<SliceConstructor>) {
        let Some(mut old) = maybe_old else { return };
        if self.received.len() < Self::MAX_CACHED {
            old.received.clear();
            self.received.push(old.received);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_slice_index_equal_to_num_slices() {
        let mut cache = SliceConstructorCache::default();
        let mut constructor = SliceConstructor::new(0, 2, &mut cache);

        assert_eq!(
            constructor.process_slice(2, &[0; SLICE_SIZE]),
            Err(ChannelError::InvalidSliceMessage)
        );
    }
}
