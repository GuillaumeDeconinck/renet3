//! Integrates the `netcode` authentication and encryption protocol with `renet_alt`'s reliability layer.
//!
//! Includes built-in data transports.

use std::{error::Error, fmt};

mod client;
#[cfg(feature = "memory_transport")]
mod memory_socket;
#[cfg(all(feature = "native_transport", not(target_family = "wasm")))]
mod native_socket;
mod server;
mod sockets;
mod websocket_socket;
mod webtransport_socket;

pub use client::*;
pub use server::*;
pub use sockets::*;

#[cfg(feature = "memory_transport")]
pub use memory_socket::*;
#[cfg(all(feature = "native_transport", not(target_family = "wasm")))]
pub use native_socket::*;
#[allow(unused_imports)]
pub use websocket_socket::*;
pub use webtransport_socket::*;

pub use renetcode_alt::{
    ClientAuthentication, ConnectToken, DisconnectReason as NetcodeDisconnectReason, NETCODE_KEY_BYTES, NETCODE_USER_DATA_BYTES,
    NetcodeError, ServerAuthentication, ServerConfig, ServerSocketConfig, TokenGenerationError, generate_random_bytes,
};

/// Sends a disconnect packet with `send`.
///
/// Nothing is sent after it, so a lost packet would only be noticed once the connection times out. It is repeated for sockets
/// that are not reliable, as in the reference implementation of `netcode`. The receiver ignores the repeated packets.
fn send_disconnect_packet<E>(is_reliable: bool, mut send: impl FnMut() -> Result<(), E>) -> Result<(), E> {
    const NUM_DISCONNECT_PACKETS: usize = 10;
    let num_packets = if is_reliable { 1 } else { NUM_DISCONNECT_PACKETS };
    (0..num_packets).try_for_each(|_| send())
}

#[derive(Debug)]
pub enum NetcodeTransportError {
    Netcode(NetcodeError),
    Renet(renet_alt::DisconnectReason),
    IO(std::io::Error),
}

impl Error for NetcodeTransportError {}

impl fmt::Display for NetcodeTransportError {
    fn fmt(&self, fmt: &mut fmt::Formatter) -> fmt::Result {
        match *self {
            NetcodeTransportError::Netcode(ref err) => err.fmt(fmt),
            NetcodeTransportError::Renet(ref err) => err.fmt(fmt),
            NetcodeTransportError::IO(ref err) => err.fmt(fmt),
        }
    }
}

impl From<renetcode_alt::NetcodeError> for NetcodeTransportError {
    fn from(inner: renetcode_alt::NetcodeError) -> Self {
        NetcodeTransportError::Netcode(inner)
    }
}

impl From<renetcode_alt::TokenGenerationError> for NetcodeTransportError {
    fn from(inner: renetcode_alt::TokenGenerationError) -> Self {
        NetcodeTransportError::Netcode(renetcode_alt::NetcodeError::TokenGenerationError(inner))
    }
}

impl From<renet_alt::DisconnectReason> for NetcodeTransportError {
    fn from(inner: renet_alt::DisconnectReason) -> Self {
        NetcodeTransportError::Renet(inner)
    }
}

impl From<std::io::Error> for NetcodeTransportError {
    fn from(inner: std::io::Error) -> Self {
        NetcodeTransportError::IO(inner)
    }
}
