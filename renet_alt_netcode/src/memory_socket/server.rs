use std::{io::ErrorKind, net::SocketAddr};

use crate::{NetcodeTransportError, ServerSocket};

use super::*;

/// Implementation of [`ServerSocket`] for a server socket using in-memory channels.
///
/// In-memory sockets are treated as encrypted and reliable by default for efficiency. Use [`Self::new_with`] to use
/// a different policy (this is useful for performance tests).
#[derive(Debug)]
pub struct MemorySocketServer {
    clients: Vec<(u16, MemorySocketChannels)>,
    encrypted: bool,
    reliable: bool,
    drain_index: usize,
}

impl MemorySocketServer {
    /// Makes a new in-memory socket for a server.
    ///
    /// Takes a vector of `(client id, socket channels)`.
    pub fn new(clients: Vec<(u16, MemorySocketChannels)>) -> Self {
        Self::new_with(clients, true, true)
    }

    /// Makes a new in-memory socket for a server with a specific encryption policy.
    ///
    /// Takes a vector of `(client id, socket channels)`.
    ///
    /// If `encrypted` is set to `true` then the memory transport will be treated *as if* it were encrypted.
    /// If you want `renet_alt` to encrypt the channel, set it to `false`.
    ///
    /// If `reliable` is set to `true` then the memory transport will downgrade all channels to unreliable.
    /// If you don't want to downgrade channels (e.g. for performance testing), set it to false.
    pub fn new_with(clients: Vec<(u16, MemorySocketChannels)>, encrypted: bool, reliable: bool) -> Self {
        Self {
            clients,
            encrypted,
            reliable,
            drain_index: 0,
        }
    }
}

impl ServerSocket for MemorySocketServer {
    fn is_encrypted(&self) -> bool {
        self.encrypted
    }
    fn is_reliable(&self) -> bool {
        self.reliable
    }

    fn addr(&self) -> std::io::Result<SocketAddr> {
        Ok(in_memory_server_addr())
    }

    fn is_closed(&mut self) -> bool {
        false
    }

    fn close(&mut self) {}
    fn connection_denied(&mut self, _: SocketAddr) {}
    fn connection_accepted(&mut self, _: u64, _: SocketAddr) {}
    fn disconnect(&mut self, _: SocketAddr) {}
    fn preupdate(&mut self) {}

    fn try_recv(&mut self, buffer: &mut [u8]) -> std::io::Result<(usize, SocketAddr)> {
        // Take one packet per client before moving to the next one, so a busy client cannot consume the caller's
        // entire receive budget.
        let num_clients = self.clients.len();
        for _ in 0..num_clients {
            let client = &mut self.clients[self.drain_index];
            self.drain_index = (self.drain_index + 1) % num_clients;
            if let Ok(packet) = client.1.receiver.try_recv() {
                buffer[..packet.len].copy_from_slice(&packet.bytes[..packet.len]);
                return Ok((packet.len, in_memory_client_addr(client.0)));
            };
        }

        Err(std::io::Error::from(ErrorKind::WouldBlock))
    }

    fn postupdate(&mut self) {}

    fn send(&mut self, addr: SocketAddr, packet: &[u8]) -> Result<(), NetcodeTransportError> {
        assert!(packet.len() <= NETCODE_MAX_PACKET_BYTES);

        let client_id = addr.port();

        let mut mem_packet = InMemoryPacket {
            len: packet.len(),
            ..Default::default()
        };
        mem_packet.bytes[..packet.len()].copy_from_slice(packet);
        let idx = self
            .clients
            .iter()
            .position(|(id, _)| *id == client_id)
            .ok_or_else(|| std::io::Error::from(ErrorKind::AddrNotAvailable))?;
        self.clients[idx]
            .1
            .sender
            .send(mem_packet)
            .map_err(|_| std::io::Error::from(ErrorKind::ConnectionAborted))?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClientSocket, new_memory_sockets};

    #[test]
    fn busy_client_does_not_starve_other_clients() {
        let (mut server, mut clients) = new_memory_sockets(vec![0, 1], false, false);
        for _ in 0..10 {
            clients[0].send(in_memory_server_addr(), b"busy").unwrap();
        }
        clients[1].send(in_memory_server_addr(), b"quiet").unwrap();

        // Two receives are enough to reach both clients, even across updates.
        let mut buffer = [0u8; NETCODE_MAX_PACKET_BYTES];
        let mut sources = Vec::new();
        for _ in 0..2 {
            server.preupdate();
            sources.push(server.try_recv(&mut buffer).unwrap().1);
        }
        assert_eq!(sources, [in_memory_client_addr(0), in_memory_client_addr(1)]);
    }
}
