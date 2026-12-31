use chacha20poly1305::aead::AeadInOut;
use chacha20poly1305::{ChaCha20Poly1305, Error as CryptoError, Key, KeyInit, Nonce, Tag, XChaCha20Poly1305, XNonce};

use crate::{ENCODED_PACKET_TAG_BYTES, NETCODE_MAC_BYTES};

pub fn decode_and_check_buffer(buffer: &[u8], protocol_id: u64) -> Result<(), ()> {
    if buffer.len() < ENCODED_PACKET_TAG_BYTES {
        return Err(());
    }
    let (_, buffer_tag) = buffer.split_at(buffer.len() - ENCODED_PACKET_TAG_BYTES);
    let protocol_tag = u64::from_le_bytes(buffer_tag.try_into().unwrap());

    if protocol_tag != protocol_id {
        return Err(());
    }

    Ok(())
}

pub fn dencrypted_in_place(buffer: &mut [u8], sequence: u64, private_key: &[u8; 32], aad: &[u8]) -> Result<(), CryptoError> {
    if buffer.len() < NETCODE_MAC_BYTES {
        return Err(CryptoError);
    }
    let mut nonce = [0; 12];
    nonce[4..12].copy_from_slice(&sequence.to_le_bytes());
    let nonce = Nonce::from(nonce);
    let (buffer, tag) = buffer.split_at_mut(buffer.len() - NETCODE_MAC_BYTES);
    let tag = Tag::try_from(&*tag).map_err(|_| CryptoError)?;

    let key = <&Key>::from(private_key);
    let cipher = ChaCha20Poly1305::new(key);

    cipher.decrypt_inout_detached(&nonce, aad, buffer.into(), &tag)
}

pub fn dencrypted_in_place_xnonce(buffer: &mut [u8], xnonce: &[u8; 24], private_key: &[u8; 32], aad: &[u8]) -> Result<(), CryptoError> {
    if buffer.len() < NETCODE_MAC_BYTES {
        return Err(CryptoError);
    }
    let xnonce = <&XNonce>::from(xnonce);
    let (buffer, tag) = buffer.split_at_mut(buffer.len() - NETCODE_MAC_BYTES);
    let tag = Tag::try_from(&*tag).map_err(|_| CryptoError)?;

    let key = <&Key>::from(private_key);
    let cipher = XChaCha20Poly1305::new(key);

    cipher.decrypt_inout_detached(xnonce, aad, buffer.into(), &tag)
}

pub fn encode_in_place(buffer: &mut [u8], protocol_id: u64) -> Result<(), ()> {
    if buffer.len() < ENCODED_PACKET_TAG_BYTES {
        return Err(());
    }
    let (_, buffer_tag) = buffer.split_at_mut(buffer.len() - ENCODED_PACKET_TAG_BYTES);
    buffer_tag.copy_from_slice(&protocol_id.to_le_bytes());
    Ok(())
}

pub fn encrypt_in_place(buffer: &mut [u8], sequence: u64, key: &[u8; 32], aad: &[u8]) -> Result<(), CryptoError> {
    if buffer.len() < NETCODE_MAC_BYTES {
        return Err(CryptoError);
    }
    let mut nonce = [0; 12];
    nonce[4..12].copy_from_slice(&sequence.to_le_bytes());
    let nonce = Nonce::from(nonce);
    let (buffer, buffer_tag) = buffer.split_at_mut(buffer.len() - NETCODE_MAC_BYTES);

    let key = <&Key>::from(key);
    let cipher = ChaCha20Poly1305::new(key);
    let tag = cipher.encrypt_inout_detached(&nonce, aad, buffer.into())?;
    buffer_tag.copy_from_slice(&tag);

    Ok(())
}

pub fn encrypt_in_place_xnonce(buffer: &mut [u8], xnonce: &[u8; 24], key: &[u8; 32], aad: &[u8]) -> Result<(), CryptoError> {
    if buffer.len() < NETCODE_MAC_BYTES {
        return Err(CryptoError);
    }
    let (buffer, buffer_tag) = buffer.split_at_mut(buffer.len() - NETCODE_MAC_BYTES);

    let xnonce = <&XNonce>::from(xnonce);
    let key = <&Key>::from(key);
    let cipher = XChaCha20Poly1305::new(key);
    let tag = cipher.encrypt_inout_detached(xnonce, aad, buffer.into())?;
    buffer_tag.copy_from_slice(&tag);

    Ok(())
}

/// Generate a buffer with random bytes using randomness from the operating system.
///
/// The implementation is provided by the `getrandom` crate. Refer to
/// `getrandom` documentation for details.
pub fn generate_random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::getrandom(&mut bytes).expect("operating system randomness unavailable");
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encode_decode_in_place() {
        let protocol_id = 42;

        let mut data = b"some packet data".to_vec();
        let data_len = data.len();
        data.extend_from_slice(&[0u8; ENCODED_PACKET_TAG_BYTES]);

        encode_in_place(&mut data, protocol_id).unwrap();
        decode_and_check_buffer(&data, protocol_id).unwrap();
        assert_eq!(&data[..data_len], b"some packet data");
    }

    #[test]
    fn test_encrypt_decrypt_in_place() {
        let key = b"an example very very secret key."; // 32-bytes
        let sequence = 2;
        let aad = b"test";

        let mut data = b"some packet data".to_vec();
        let data_len = data.len();
        data.extend_from_slice(&[0u8; NETCODE_MAC_BYTES]);

        encrypt_in_place(&mut data, sequence, key, aad).unwrap();
        dencrypted_in_place(&mut data, sequence, key, aad).unwrap();
        assert_eq!(&data[..data_len], b"some packet data");
    }

    #[test]
    fn legacy_ciphertexts_and_authentication() {
        // Fixtures generated with chacha20poly1305 0.10.1, the previous dependency.
        let key = b"an example very very secret key.";
        let aad = b"test";
        let packet = [
            218, 206, 148, 186, 155, 196, 186, 185, 103, 140, 250, 188, 238, 53, 225, 35, 167, 89, 171, 219, 23, 230, 44, 89, 254, 180, 78,
            118, 16, 19, 253, 166,
        ];
        let token = [
            26, 138, 11, 188, 110, 235, 7, 185, 98, 75, 129, 202, 125, 0, 52, 30, 255, 23, 42, 209, 219, 194, 130, 71, 116, 53, 223, 189,
            52, 13, 149, 219,
        ];
        let mut plain = b"some packet data".to_vec();
        plain.extend_from_slice(&[0; NETCODE_MAC_BYTES]);
        let mut encrypted = plain.clone();
        encrypt_in_place(&mut encrypted, 2, key, aad).unwrap();
        assert_eq!(encrypted, packet);
        dencrypted_in_place(&mut encrypted, 2, key, aad).unwrap();
        assert_eq!(&encrypted[..16], &plain[..16]);
        let mut encrypted = plain;
        encrypt_in_place_xnonce(&mut encrypted, &[7; 24], key, aad).unwrap();
        assert_eq!(encrypted, token);
        dencrypted_in_place_xnonce(&mut encrypted, &[7; 24], key, aad).unwrap();
        assert_eq!(&encrypted[..16], b"some packet data");
        let mut tampered = packet;
        tampered[0] ^= 1;
        assert!(dencrypted_in_place(&mut tampered, 2, key, aad).is_err());
        let mut tampered = token;
        tampered[31] ^= 1;
        assert!(dencrypted_in_place_xnonce(&mut tampered, &[7; 24], key, aad).is_err());
    }
}
