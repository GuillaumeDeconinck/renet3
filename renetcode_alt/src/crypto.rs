use chacha20::{R20, hchacha};
use chacha20poly1305::aead::AeadInOut;
use chacha20poly1305::{Error as CryptoError, Key, KeyInit, Tag, XChaCha20Poly1305, XNonce};

use crate::{ENCODED_PACKET_TAG_BYTES, NETCODE_CLIENT_SALT_BYTES, NETCODE_KEY_BYTES, NETCODE_MAC_BYTES, NETCODE_SERVER_NONCE_BYTES};

#[cfg(all(feature = "ring", not(target_family = "wasm")))]
use with_ring as packet_cipher;
#[cfg(not(all(feature = "ring", not(target_family = "wasm"))))]
use with_rust_crypto as packet_cipher;

/// ChaCha20-Poly1305 with the `chacha20poly1305` crate.
#[cfg(any(test, not(all(feature = "ring", not(target_family = "wasm")))))]
mod with_rust_crypto {
    use super::{CryptoError, NETCODE_MAC_BYTES};
    use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Tag, aead::AeadInOut};

    pub fn encrypt(data: &mut [u8], nonce: [u8; 12], key: &[u8; 32], aad: &[u8]) -> Result<[u8; NETCODE_MAC_BYTES], CryptoError> {
        let cipher = ChaCha20Poly1305::new(key.into());
        Ok(cipher.encrypt_inout_detached(&nonce.into(), aad, data.into())?.into())
    }

    pub fn decrypt(data: &mut [u8], tag: [u8; NETCODE_MAC_BYTES], nonce: [u8; 12], key: &[u8; 32], aad: &[u8]) -> Result<(), CryptoError> {
        let cipher = ChaCha20Poly1305::new(key.into());
        cipher.decrypt_inout_detached(&nonce.into(), aad, data.into(), &Tag::from(tag))
    }
}

/// ChaCha20-Poly1305 with the `ring` crate.
#[cfg(all(feature = "ring", not(target_family = "wasm")))]
mod with_ring {
    use super::{CryptoError, NETCODE_MAC_BYTES};
    use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, Tag, UnboundKey};

    fn cipher(key: &[u8; 32]) -> Result<LessSafeKey, CryptoError> {
        let key = UnboundKey::new(&CHACHA20_POLY1305, key).map_err(|_| CryptoError)?;
        Ok(LessSafeKey::new(key))
    }

    pub fn encrypt(data: &mut [u8], nonce: [u8; 12], key: &[u8; 32], aad: &[u8]) -> Result<[u8; NETCODE_MAC_BYTES], CryptoError> {
        let tag = cipher(key)?
            .seal_in_place_separate_tag(Nonce::assume_unique_for_key(nonce), Aad::from(aad), data)
            .map_err(|_| CryptoError)?;
        tag.as_ref().try_into().map_err(|_| CryptoError)
    }

    pub fn decrypt(data: &mut [u8], tag: [u8; NETCODE_MAC_BYTES], nonce: [u8; 12], key: &[u8; 32], aad: &[u8]) -> Result<(), CryptoError> {
        cipher(key)?
            .open_in_place_separate_tag(Nonce::assume_unique_for_key(nonce), Aad::from(aad), Tag::from(tag), data, 0..)
            .map(|_| ())
            .map_err(|_| CryptoError)
    }
}

fn packet_nonce(sequence: u64) -> [u8; 12] {
    let mut nonce = [0; 12];
    nonce[4..12].copy_from_slice(&sequence.to_le_bytes());
    nonce
}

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

/// Decrypts a buffer that ends with its tag.
///
/// The content of the buffer is unspecified after an error.
pub fn dencrypted_in_place(buffer: &mut [u8], sequence: u64, private_key: &[u8; 32], aad: &[u8]) -> Result<(), CryptoError> {
    if buffer.len() < NETCODE_MAC_BYTES {
        return Err(CryptoError);
    }
    let (buffer, tag) = buffer.split_at_mut(buffer.len() - NETCODE_MAC_BYTES);
    let tag = (&*tag).try_into().map_err(|_| CryptoError)?;

    packet_cipher::decrypt(buffer, tag, packet_nonce(sequence), private_key, aad)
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
    let (buffer, buffer_tag) = buffer.split_at_mut(buffer.len() - NETCODE_MAC_BYTES);

    let tag = packet_cipher::encrypt(buffer, packet_nonce(sequence), key, aad)?;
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

/// Derives the key that encrypts packets in one direction of a single connection attempt.
///
/// Packet sequences are used as encryption nonces and restart in each connection, so the keys in connect tokens must
/// never encrypt packets directly.
pub fn derive_packet_key(
    token_key: &[u8; NETCODE_KEY_BYTES],
    client_salt: &[u8; NETCODE_CLIENT_SALT_BYTES],
    server_nonce: &[u8; NETCODE_SERVER_NONCE_BYTES],
) -> [u8; NETCODE_KEY_BYTES] {
    let mut input = [0; NETCODE_CLIENT_SALT_BYTES + NETCODE_SERVER_NONCE_BYTES];
    input[..NETCODE_CLIENT_SALT_BYTES].copy_from_slice(client_salt);
    input[NETCODE_CLIENT_SALT_BYTES..].copy_from_slice(server_nonce);

    hchacha::<R20>(token_key.into(), (&input).into()).into()
}

/// Generate a buffer with random bytes using randomness from the operating system.
///
/// The implementation is provided by the `getrandom` crate. Refer to
/// `getrandom` documentation for details.
pub fn generate_random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("operating system randomness unavailable");
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected keys are from the test suites of the reference netcode 1.03 implementations.
    #[test]
    fn derived_packet_keys_match_reference() {
        let client_to_server_key = std::array::from_fn(|i| i as u8 * 3 + 1);
        let server_to_client_key = std::array::from_fn(|i| i as u8 * 5 + 2);
        let client_salt = std::array::from_fn(|i| i as u8 * 19 + 21);
        let server_nonce = std::array::from_fn(|i| i as u8 * 23 + 29);

        assert_eq!(
            derive_packet_key(&client_to_server_key, &client_salt, &server_nonce),
            [
                0xa5, 0x22, 0x50, 0x53, 0xdd, 0xed, 0xab, 0xd2, 0xfd, 0xf7, 0x37, 0x92, 0x4c, 0x4e, 0x7c, 0xda, 0x5c, 0x2f, 0x33, 0x4f,
                0xe7, 0x89, 0x57, 0xb4, 0x99, 0xad, 0xf7, 0xe0, 0xad, 0x14, 0x71, 0xdf,
            ]
        );
        assert_eq!(
            derive_packet_key(&server_to_client_key, &client_salt, &server_nonce),
            [
                0x8b, 0xe2, 0xca, 0xf2, 0x6f, 0x26, 0xa9, 0xbc, 0x17, 0x10, 0x17, 0x2d, 0xef, 0x25, 0x0a, 0xd1, 0xb5, 0xbc, 0xf5, 0x43,
                0x13, 0x8d, 0x75, 0x34, 0x99, 0x4a, 0xe6, 0x5d, 0xdc, 0x25, 0xa6, 0xfb,
            ]
        );
    }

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

    /// Servers and clients can use different implementations.
    #[cfg(all(feature = "ring", not(target_family = "wasm")))]
    #[test]
    fn ring_is_compatible_with_rust_crypto() {
        for len in 0..=crate::NETCODE_MAX_PACKET_BYTES {
            let key = generate_random_bytes();
            let nonce = packet_nonce(u64::from_le_bytes(generate_random_bytes()));
            let aad: [u8; 30] = generate_random_bytes();
            let aad = &aad[..len % 31];
            let plain: Vec<u8> = (0..len).map(|i| (i * 7) as u8).collect();

            let mut encrypted = plain.clone();
            let tag = with_ring::encrypt(&mut encrypted, nonce, &key, aad).unwrap();
            let mut expected = plain.clone();
            let expected_tag = with_rust_crypto::encrypt(&mut expected, nonce, &key, aad).unwrap();
            assert_eq!((&encrypted, tag), (&expected, expected_tag), "{len} bytes");

            let mut decrypted = encrypted.clone();
            with_ring::decrypt(&mut decrypted, tag, nonce, &key, aad).unwrap();
            assert_eq!(decrypted, plain);
            let mut decrypted = encrypted.clone();
            with_rust_crypto::decrypt(&mut decrypted, tag, nonce, &key, aad).unwrap();
            assert_eq!(decrypted, plain);

            let mut wrong_tag = tag;
            wrong_tag[len % NETCODE_MAC_BYTES] ^= 1;
            assert!(with_ring::decrypt(&mut encrypted.clone(), wrong_tag, nonce, &key, aad).is_err());
            assert!(with_ring::decrypt(&mut encrypted, tag, nonce, &key, b"other data").is_err());
        }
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
