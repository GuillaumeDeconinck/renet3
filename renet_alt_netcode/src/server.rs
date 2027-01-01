use std::{io, net::SocketAddr, time::Duration};

use renetcode_alt::{NETCODE_MAX_PACKET_BYTES, NETCODE_USER_DATA_BYTES, NetcodeServer, ServerConfig, ServerResult};
use renetcode_alt::{ServerAuthentication, ServerSocketConfig};

use renet_alt::{ClientId, DisconnectReason, RenetServer};

use super::{NetcodeTransportError, ServerSocket, send_disconnect_packet};

/// Windows error for received datagrams that are larger than the buffer. The datagram is discarded.
const WSAEMSGSIZE: i32 = 10040;

/// Config for setting up a [`NetcodeServerTransport`].
///
/// Will be converted to a [`ServerConfig`].
pub struct ServerSetupConfig {
    pub current_time: Duration,
    /// Maximum time in seconds that a connect token may live.
    /// Used to reject tokens potentially created before the server started.
    pub max_token_lifetime: u16,
    /// Maximum numbers of clients that can be connected at a time.
    pub max_clients: usize,
    /// Unique identifier for this particular game/application.
    /// You can use a hash function with the current version of the game to generate this value
    /// so that older versions cannot connect to newer versions.
    pub protocol_id: u64,
    /// Public addresses for each socket associated with this server.
    pub socket_addresses: Vec<Vec<SocketAddr>>,
    /// Authentication configuration for the server
    pub authentication: ServerAuthentication,
}

/// Convenience wrapper for [`ServerSocket`].
///
/// Used in [`NetcodeServerTransport::new_with_sockets`].
pub struct BoxedSocket(Box<dyn ServerSocket>);

impl BoxedSocket {
    /// Makes a new boxed socket.
    pub fn new(socket: impl ServerSocket) -> Self {
        Self(Box::new(socket))
    }
}

#[derive(Debug)]
pub struct NetcodeServerTransport {
    sockets: Vec<Box<dyn ServerSocket>>,
    netcode_server: NetcodeServer,
    buffer: [u8; NETCODE_MAX_PACKET_BYTES],
    /// `None` if the limit depends on the maximum number of clients.
    max_packets_per_update: Option<usize>,
}

impl NetcodeServerTransport {
    /// Lowest default for [`Self::set_max_packets_per_update`].
    pub const DEFAULT_MAX_PACKETS_PER_UPDATE: usize = 256;

    /// The default limit also allows this many packets for each of the [`Self::max_clients`].
    pub const DEFAULT_MAX_PACKETS_PER_CLIENT: usize = 4;

    /// Makes a new server transport that uses `netcode` for managing connections and data flow.
    pub fn new(server_config: ServerSetupConfig, socket: impl ServerSocket) -> Result<Self, std::io::Error> {
        Self::new_with_sockets(server_config, vec![BoxedSocket::new(socket)])
    }

    /// Makes a new server transport that uses `netcode` for managing connections and data flow.
    ///
    /// Multiple [`ServerSockets`](ServerSocket) may be inserted. Each socket must line
    /// up 1:1 with socket entries in [`ServerSetupConfig::socket_addresses`].
    pub fn new_with_sockets(mut server_config: ServerSetupConfig, mut boxed: Vec<BoxedSocket>) -> Result<Self, std::io::Error> {
        if server_config.socket_addresses.is_empty() {
            panic!("netcode server transport must have at least 1 socket");
        }
        if server_config.socket_addresses.len() != boxed.len() {
            panic!("server config does not match the number of sockets");
        }

        // Unwrap the boxed sockets so they can be accessed as raw boxes.
        let mut sockets = Vec::with_capacity(boxed.len());
        for socket in boxed.drain(..) {
            sockets.push(socket.0);
        }

        // Transfer config details, use the actual socket impls to determine whether the sockets need netcode encryption.
        let mut socket_configs = Vec::with_capacity(sockets.len());
        let mut socket_addresses = std::mem::take(&mut server_config.socket_addresses);
        for (addrs, socket) in socket_addresses.drain(..).zip(sockets.iter()) {
            socket_configs.push(ServerSocketConfig {
                needs_encryption: !socket.is_encrypted(),
                public_addresses: addrs,
            });
        }

        let server_config = ServerConfig {
            current_time: server_config.current_time,
            max_token_lifetime: server_config.max_token_lifetime,
            max_clients: server_config.max_clients,
            protocol_id: server_config.protocol_id,
            sockets: socket_configs,
            authentication: server_config.authentication,
        };

        Ok(Self {
            sockets,
            netcode_server: NetcodeServer::new(server_config),
            buffer: [0; NETCODE_MAX_PACKET_BYTES],
            max_packets_per_update: None,
        })
    }

    /// Returns the server's public addresses for the first transport socket.
    pub fn addresses(&self) -> Vec<SocketAddr> {
        self.get_addresses(0).unwrap()
    }

    /// Returns the server's public addresses for a given `socket_id`.
    pub fn get_addresses(&self, socket_id: usize) -> Option<Vec<SocketAddr>> {
        if socket_id >= self.sockets.len() {
            return None;
        }
        Some(self.netcode_server.addresses(socket_id))
    }

    /// Returns the maximum number of clients that can be connected.
    pub fn max_clients(&self) -> usize {
        self.netcode_server.max_clients()
    }

    /// Update the maximum numbers of clients that can be connected.
    ///
    /// Changing the `max_clients` to a lower value than the current number of connect clients
    /// does not disconnect clients. So [`NetcodeServerTransport::connected_clients()`] can
    /// return a higher value than [`NetcodeServerTransport::max_clients()`].
    pub fn set_max_clients(&mut self, max_clients: usize) {
        self.netcode_server.set_max_clients(max_clients);
    }

    /// Returns the maximum number of packets received from each socket per [`Self::update`].
    pub fn max_packets_per_update(&self) -> usize {
        self.max_packets_per_update
            .unwrap_or_else(|| (self.max_clients() * Self::DEFAULT_MAX_PACKETS_PER_CLIENT).max(Self::DEFAULT_MAX_PACKETS_PER_UPDATE))
    }

    /// Sets the maximum number of packets received from each socket per [`Self::update`].
    ///
    /// The limit is shared by all clients of a socket. Remaining packets are left in the socket for the next update, so
    /// raise this if clients send many packets or the server has a low tick rate. Values below 1 are treated as 1.
    ///
    /// By default the limit is [`Self::DEFAULT_MAX_PACKETS_PER_CLIENT`] for each of the [`Self::max_clients`], and at least
    /// [`Self::DEFAULT_MAX_PACKETS_PER_UPDATE`]. A limit set here does not change with the number of clients.
    pub fn set_max_packets_per_update(&mut self, max_packets: usize) {
        self.max_packets_per_update = Some(max_packets.max(1));
    }

    /// Returns current number of clients connected.
    pub fn connected_clients(&self) -> usize {
        self.netcode_server.connected_clients()
    }

    /// Returns the user data for client if connected.
    pub fn user_data(&self, client_id: ClientId) -> Option<[u8; NETCODE_USER_DATA_BYTES]> {
        self.netcode_server.user_data(client_id)
    }

    /// Returns the client socket id and address if connected.
    pub fn client_addr(&self, client_id: ClientId) -> Option<(usize, SocketAddr)> {
        self.netcode_server.client_addr(client_id)
    }

    /// Disconnects all connected clients.
    ///
    /// This sends the disconnect packet instantly, use this when closing/exiting games,
    /// should use [RenetServer::disconnect_all] otherwise.
    pub fn disconnect_all(&mut self, server: &mut RenetServer) {
        for client_id in self.netcode_server.clients_id() {
            let server_result = self.netcode_server.disconnect(client_id);
            handle_server_result(server_result, &mut self.sockets, server);
        }
    }

    /// Returns the duration since the connected client last received a packet.
    ///
    /// Useful to detect users that are timing out.
    pub fn time_since_last_received_packet(&self, client_id: ClientId) -> Option<Duration> {
        self.netcode_server.time_since_last_received_packet(client_id)
    }

    /// Advances the transport by the duration, and receive packets from the network.
    pub fn update(&mut self, duration: Duration, server: &mut RenetServer) -> Result<(), Vec<NetcodeTransportError>> {
        self.netcode_server.update(duration);

        let mut transport_errors = Vec::default();
        for socket_id in 0..self.sockets.len() {
            self.sockets[socket_id].preupdate();

            for _ in 0..self.max_packets_per_update() {
                match self.sockets[socket_id].try_recv(&mut self.buffer) {
                    Ok((len, addr)) => {
                        let server_result = self.netcode_server.process_packet(socket_id, addr, &mut self.buffer[..len]);
                        handle_server_result(server_result, &mut self.sockets, server);
                    }
                    Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(ref e) if e.kind() == io::ErrorKind::Interrupted => break,
                    Err(ref e) if e.kind() == io::ErrorKind::ConnectionReset => continue,
                    Err(ref e) if e.raw_os_error() == Some(WSAEMSGSIZE) => continue,
                    Err(e) => {
                        transport_errors.push(e.into());
                        break;
                    }
                };
            }
        }

        for (slot_idx, client_id) in self.netcode_server.clients_id_with_slots() {
            let server_result = self.netcode_server.update_client(slot_idx, client_id);
            handle_server_result(server_result, &mut self.sockets, server);
        }

        for disconnection_id in self
            .netcode_server
            .clients_id_iter()
            .filter(|&id| !server.is_connected(id))
            .collect::<Vec<_>>()
        {
            let server_result = self.netcode_server.disconnect(disconnection_id);
            handle_server_result(server_result, &mut self.sockets, server);
        }

        for socket in self.sockets.iter_mut() {
            socket.postupdate();
        }

        if !transport_errors.is_empty() {
            return Err(transport_errors);
        }

        Ok(())
    }

    /// Sends packets to connected clients.
    ///
    /// Disconnects clients if their address connections are broken.
    pub fn send_packets(&mut self, server: &mut RenetServer) {
        for (slot_idx, client_id) in self.netcode_server.clients_id_with_slots() {
            let Ok(packets) = server.get_packets_to_send(client_id) else {
                continue;
            };

            let mut client_disconnected = false;
            for packet in packets {
                let (send_result, socket_id, addr) = match self.netcode_server.generate_payload_packet(slot_idx, client_id, packet) {
                    Ok((socket_id, addr, payload)) => (self.sockets[socket_id].send(addr, payload), socket_id, addr),
                    Err(e) => {
                        log::error!("Failed to encrypt payload packet for client {client_id}: {e}");
                        break;
                    }
                };

                match send_result {
                    Ok(()) => (),
                    Err(NetcodeTransportError::IO(ref e)) if e.kind() == io::ErrorKind::ConnectionAborted => {
                        client_disconnected = true;
                        break;
                    }
                    Err(e) => {
                        log::error!("Failed to send packet to client {client_id} ({socket_id}/{addr}): {e}");
                        break;
                    }
                }
            }

            // Outside the loop since `packets` has `server` lifetime.
            if client_disconnected {
                // Manually disconnect the client if the client's address is disconnected.
                server.remove_connection(client_id);
                // Ignore the server result since this client is not connected.
                let _ = self.netcode_server.disconnect(client_id);
            } else {
                // Follow up with a ping if keepalive is required.
                let server_result = self.netcode_server.generate_client_ping(slot_idx, client_id);
                handle_server_result(server_result, &mut self.sockets, server);
            }
        }
    }

    /// Returns `true` if the client is currently managed by this transport.
    pub fn has_client(&self, client_id: ClientId) -> bool {
        self.netcode_server.is_client_connected(client_id)
    }

    /// Returns an iterator over the ids of clients currently managed by this transport.
    pub fn clients_id_iter(&self) -> impl Iterator<Item = ClientId> + '_ {
        self.netcode_server.clients_id_iter()
    }
}

fn handle_server_result(server_result: ServerResult, sockets: &mut [Box<dyn ServerSocket>], reliable_server: &mut RenetServer) {
    let send_packet = |sockets: &mut [Box<dyn ServerSocket>], packet: &[u8], socket_id: usize, addr: SocketAddr| {
        if let Err(err) = sockets[socket_id].send(addr, packet) {
            log::trace!("Failed to send packet to {socket_id}/{addr}: {err}");
        }
    };

    match server_result {
        ServerResult::None => {}
        ServerResult::Error { addr, socket_id } => {
            sockets[socket_id].disconnect(addr);
        }
        ServerResult::ConnectionDenied { addr, socket_id, payload } => {
            if let Some(payload) = payload {
                send_packet(sockets, payload, socket_id, addr);
            }
            sockets[socket_id].connection_denied(addr);
        }
        ServerResult::ConnectionAccepted {
            client_id,
            addr,
            socket_id,
            payload,
        } => {
            sockets[socket_id].connection_accepted(client_id, addr);
            send_packet(sockets, payload, socket_id, addr);
        }
        ServerResult::PacketToSend { payload, addr, socket_id } => {
            send_packet(sockets, payload, socket_id, addr);
        }
        ServerResult::Payload { client_id, payload } => {
            if let Err(e) = reliable_server.process_packet_from(payload, client_id) {
                log::error!("Error while processing payload for {}: {}", client_id, e);
            }
        }
        ServerResult::ClientConnected {
            client_id,
            user_data: _,
            addr,
            payload,
            socket_id,
        } => {
            reliable_server.add_connection(client_id, sockets[socket_id].is_reliable());
            send_packet(sockets, payload, socket_id, addr);
        }
        ServerResult::ClientDisconnected {
            client_id,
            addr,
            payload,
            socket_id,
            disconnected_by_client,
        } => {
            if disconnected_by_client {
                reliable_server.disconnect_with_reason(client_id, DisconnectReason::DisconnectedByClient);
            }
            reliable_server.remove_connection(client_id);
            if let Some(payload) = payload {
                let socket = &mut sockets[socket_id];
                if let Err(err) = send_disconnect_packet(socket.is_reliable(), || socket.send(addr, payload)) {
                    log::trace!("Failed to send disconnect packet to {socket_id}/{addr}: {err}");
                }
            }
            sockets[socket_id].disconnect(addr);
        }
    }
}

#[cfg(test)]
mod receive_budget_tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[derive(Debug)]
    struct PacketBatchSocket {
        packets_remaining: usize,
        packets_returned: Arc<AtomicUsize>,
        addr: SocketAddr,
    }

    impl ServerSocket for PacketBatchSocket {
        fn is_encrypted(&self) -> bool {
            false
        }

        fn is_reliable(&self) -> bool {
            false
        }

        fn addr(&self) -> io::Result<SocketAddr> {
            Ok(self.addr)
        }

        fn is_closed(&mut self) -> bool {
            false
        }

        fn close(&mut self) {}

        fn connection_denied(&mut self, _addr: SocketAddr) {}

        fn connection_accepted(&mut self, _client_id: u64, _addr: SocketAddr) {}

        fn disconnect(&mut self, _addr: SocketAddr) {}

        fn preupdate(&mut self) {}

        fn try_recv(&mut self, _buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
            if self.packets_remaining == 0 {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            self.packets_remaining -= 1;
            self.packets_returned.fetch_add(1, Ordering::Relaxed);
            Ok((0, self.addr))
        }

        fn postupdate(&mut self) {}

        fn send(&mut self, _addr: SocketAddr, _packet: &[u8]) -> Result<(), NetcodeTransportError> {
            Ok(())
        }
    }

    #[test]
    fn receives_at_most_256_packets_per_socket_per_update() {
        let addr: SocketAddr = "127.0.0.1:5000".parse().unwrap();
        let packets_returned = Arc::new(AtomicUsize::new(0));
        let socket = PacketBatchSocket {
            packets_remaining: 300,
            packets_returned: Arc::clone(&packets_returned),
            addr,
        };
        let mut transport = NetcodeServerTransport::new(
            ServerSetupConfig {
                current_time: Duration::ZERO,
                max_token_lifetime: 30,
                max_clients: 1,
                protocol_id: 7,
                socket_addresses: vec![vec![addr]],
                authentication: ServerAuthentication::Unsecure,
            },
            socket,
        )
        .unwrap();
        let mut server = RenetServer::new(renet_alt::ConnectionConfig::test());

        transport.update(Duration::ZERO, &mut server).unwrap();
        assert_eq!(packets_returned.load(Ordering::Relaxed), 256);

        transport.set_max_packets_per_update(10);
        transport.update(Duration::from_millis(16), &mut server).unwrap();
        assert_eq!(packets_returned.load(Ordering::Relaxed), 266);

        transport.set_max_packets_per_update(256);
        transport.update(Duration::from_millis(16), &mut server).unwrap();
        assert_eq!(packets_returned.load(Ordering::Relaxed), 300);
    }

    /// A full server must be able to receive at least one packet from each client per update, otherwise packets accumulate
    /// in the socket until they are dropped.
    #[test]
    fn default_receive_limit_fits_a_packet_from_each_client() {
        const MAX_CLIENTS: usize = 400;
        let addr: SocketAddr = "127.0.0.1:5000".parse().unwrap();
        let packets_returned = Arc::new(AtomicUsize::new(0));
        let socket = PacketBatchSocket {
            packets_remaining: MAX_CLIENTS,
            packets_returned: Arc::clone(&packets_returned),
            addr,
        };
        let mut transport = NetcodeServerTransport::new(
            ServerSetupConfig {
                current_time: Duration::ZERO,
                max_token_lifetime: 30,
                max_clients: MAX_CLIENTS,
                protocol_id: 7,
                socket_addresses: vec![vec![addr]],
                authentication: ServerAuthentication::Unsecure,
            },
            socket,
        )
        .unwrap();
        let mut server = RenetServer::new(renet_alt::ConnectionConfig::test());

        transport.update(Duration::ZERO, &mut server).unwrap();
        assert_eq!(packets_returned.load(Ordering::Relaxed), MAX_CLIENTS);

        // The default follows the client limit, until a limit is set.
        assert_eq!(transport.max_packets_per_update(), 1600);
        transport.set_max_clients(10);
        assert_eq!(transport.max_packets_per_update(), 256);
        transport.set_max_packets_per_update(50);
        transport.set_max_clients(400);
        assert_eq!(transport.max_packets_per_update(), 50);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[derive(Debug)]
    struct ErrorThenWouldBlockSocket {
        error: Option<io::Error>,
        receive_calls: Arc<AtomicUsize>,
        addr: SocketAddr,
    }

    impl ServerSocket for ErrorThenWouldBlockSocket {
        fn is_encrypted(&self) -> bool {
            false
        }

        fn is_reliable(&self) -> bool {
            false
        }

        fn addr(&self) -> io::Result<SocketAddr> {
            Ok(self.addr)
        }

        fn is_closed(&mut self) -> bool {
            false
        }

        fn close(&mut self) {}

        fn connection_denied(&mut self, _addr: SocketAddr) {}

        fn connection_accepted(&mut self, _client_id: u64, _addr: SocketAddr) {}

        fn disconnect(&mut self, _addr: SocketAddr) {}

        fn preupdate(&mut self) {}

        fn try_recv(&mut self, _buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
            self.receive_calls.fetch_add(1, Ordering::Relaxed);
            Err(self.error.take().unwrap_or_else(|| io::ErrorKind::WouldBlock.into()))
        }

        fn postupdate(&mut self) {}

        fn send(&mut self, _addr: SocketAddr, _packet: &[u8]) -> Result<(), NetcodeTransportError> {
            Ok(())
        }
    }

    /// Runs one update on a socket that returns `error` once. Returns the update result and number of receive calls.
    fn update_with_socket_error(error: io::Error) -> (Result<(), Vec<NetcodeTransportError>>, usize) {
        const TEST_KEY: &[u8; renetcode_alt::NETCODE_KEY_BYTES] = b"an example very very secret key.";
        let addr: SocketAddr = "127.0.0.1:5000".parse().unwrap();
        let receive_calls = Arc::new(AtomicUsize::new(0));
        let socket = ErrorThenWouldBlockSocket {
            error: Some(error),
            receive_calls: Arc::clone(&receive_calls),
            addr,
        };
        let mut transport = NetcodeServerTransport::new(
            ServerSetupConfig {
                current_time: Duration::ZERO,
                max_token_lifetime: 30,
                max_clients: 1,
                protocol_id: 7,
                socket_addresses: vec![vec![addr]],
                authentication: ServerAuthentication::Secure { private_key: *TEST_KEY },
            },
            socket,
        )
        .unwrap();
        let mut server = RenetServer::new(renet_alt::ConnectionConfig::test());

        let result = transport.update(Duration::ZERO, &mut server);
        (result, receive_calls.load(Ordering::Relaxed))
    }

    #[test]
    fn stops_receiving_from_socket_after_nonrecoverable_error() {
        let (result, receive_calls) = update_with_socket_error(io::ErrorKind::Other.into());
        assert!(result.is_err());
        assert_eq!(receive_calls, 1);
    }

    /// Windows reports `ConnectionReset` on a UDP socket when an earlier send reached a closed port. It must not prevent
    /// receiving packets from other clients.
    #[test]
    fn keeps_receiving_from_socket_after_connection_reset() {
        let (result, receive_calls) = update_with_socket_error(io::ErrorKind::ConnectionReset.into());
        assert!(result.is_ok());
        assert_eq!(receive_calls, 2);
    }

    /// Windows reports `WSAEMSGSIZE` for datagrams larger than the buffer, which anyone can send. It must not prevent
    /// receiving packets from clients.
    #[test]
    fn keeps_receiving_from_socket_after_oversized_datagram() {
        let (result, receive_calls) = update_with_socket_error(io::Error::from_raw_os_error(10040));
        assert!(result.is_ok());
        assert_eq!(receive_calls, 2);
    }
}
