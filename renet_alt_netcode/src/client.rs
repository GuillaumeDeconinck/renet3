use std::{io, net::SocketAddr, time::Duration};

use renetcode_alt::{ClientAuthentication, DisconnectReason, NETCODE_MAX_PACKET_BYTES, NetcodeClient, NetcodeError};

use renet_alt::{ClientId, RenetClient};

use super::{ClientSocket, NetcodeTransportError, send_disconnect_packet};

/// Limits how long [`NetcodeClientTransport::update`] can spend on a socket that keeps returning recoverable errors.
const MAX_RECOVERABLE_ERRORS_PER_UPDATE: usize = 256;

/// Windows error for received datagrams that are larger than the buffer. The datagram is discarded.
const WSAEMSGSIZE: i32 = 10040;

#[derive(Debug)]
pub struct NetcodeClientTransport {
    socket: Box<dyn ClientSocket>,
    netcode_client: NetcodeClient,
    buffer: [u8; NETCODE_MAX_PACKET_BYTES],
}

impl NetcodeClientTransport {
    /// Makes a new client transport with the given [`ClientSocket`].
    pub fn new(current_time: Duration, authentication: ClientAuthentication, socket: impl ClientSocket) -> Result<Self, NetcodeError> {
        let netcode_client = NetcodeClient::new(current_time, authentication)?.set_encryption_policy(!socket.is_encrypted());

        Ok(Self {
            socket: Box::new(socket),
            netcode_client,
            buffer: [0u8; NETCODE_MAX_PACKET_BYTES],
        })
    }

    /// Gets the internal socket's [`ClientSocket::is_reliable`] value.
    pub fn is_reliable(&self) -> bool {
        self.socket.is_reliable()
    }

    /// Gets the client's [`SocketAddr`].
    ///
    /// Will return an error if the client doesn't have an address (e.g. a WebTransport client).
    pub fn addr(&self) -> io::Result<SocketAddr> {
        self.socket.addr()
    }

    /// Returns the client's id.
    pub fn client_id(&self) -> ClientId {
        self.netcode_client.client_id()
    }

    /// Returns `true` if the netcode client is connected.
    pub fn is_connected(&self) -> bool {
        self.netcode_client.is_connected()
    }

    /// Returns `true` if the netcode client is connecting.
    pub fn is_connecting(&self) -> bool {
        self.netcode_client.is_connecting()
    }

    /// Returns `true` if the netcode client is disconnected.
    pub fn is_disconnected(&self) -> bool {
        self.netcode_client.is_disconnected()
    }

    /// Returns the duration since the client last received a packet.
    ///
    /// Useful to detect timeouts.
    pub fn time_since_last_received_packet(&self) -> Duration {
        self.netcode_client.time_since_last_received_packet()
    }

    /// Disconnects the client from the transport layer.
    ///
    /// This sends the disconnect packet instantly, use this when closing/exiting games,
    /// should use [RenetClient::disconnect] otherwise.
    pub fn disconnect(&mut self) {
        if self.netcode_client.is_disconnected() {
            return;
        }

        match self.netcode_client.disconnect() {
            Ok(Some((addr, packet))) => {
                if let Err(e) = send_disconnect_packet(self.socket.is_reliable(), || self.socket.send(addr, packet)) {
                    log::error!("Failed to send disconnect packet: {e}");
                }
            }
            Ok(None) => {} // The server has not responded yet.
            Err(e) => log::error!("Failed to generate disconnect packet: {e}"),
        }
    }

    /// If the client is disconnected, returns the reason.
    pub fn disconnect_reason(&self) -> Option<DisconnectReason> {
        self.netcode_client.disconnect_reason()
    }

    /// Sends packets to the server.
    ///
    /// Should be called every tick.
    pub fn send_packets(&mut self, connection: &mut RenetClient) -> Result<(), NetcodeTransportError> {
        if let Some(reason) = self.netcode_client.disconnect_reason() {
            return Err(NetcodeError::Disconnected(reason).into());
        }

        let packets = connection.get_packets_to_send();
        for packet in packets {
            let (addr, payload) = self.netcode_client.generate_payload_packet(packet)?;
            self.socket.send(addr, payload)?;
        }

        // Follow up with a ping if keepalive or connection ping is needed
        if let Some((packet, addr)) = self.netcode_client.generate_ping() {
            self.socket.send(addr, packet)?;
        }

        Ok(())
    }

    /// Advances the transport by the duration, and receive packets from the network.
    ///
    /// Errors from the socket do not disconnect the client, it only disconnects if it times out. Use
    /// [`Self::is_disconnected`] to check if the connection was lost.
    pub fn update(&mut self, duration: Duration, client: &mut RenetClient) -> Result<(), NetcodeTransportError> {
        if let Some(reason) = self.netcode_client.disconnect_reason() {
            // Mark the client as disconnected if an error occurred in the transport layer
            client.disconnect_due_to_transport();
            self.socket.close();

            return Err(NetcodeError::Disconnected(reason).into());
        }

        if self.socket.is_closed() {
            client.disconnect_due_to_transport();
        }

        if let Some(error) = client.disconnect_reason() {
            let disconnect_packet = self.netcode_client.disconnect()?;
            if !self.socket.is_closed() {
                if let Some((addr, packet)) = disconnect_packet {
                    send_disconnect_packet(self.socket.is_reliable(), || self.socket.send(addr, packet))?;
                }
                self.socket.close();
            }
            return Err(error.into());
        }

        if self.netcode_client.is_connected() {
            client.set_connected();
        } else if self.netcode_client.is_connecting() {
            client.set_connecting();
        }

        self.socket.preupdate();

        let mut recoverable_errors = 0;
        let mut result = Ok(());
        loop {
            let packet = match self.socket.try_recv(&mut self.buffer) {
                Ok((len, addr)) => {
                    if addr != self.netcode_client.server_addr() {
                        log::debug!("Discarded packet from unknown server {:?}", addr);
                        continue;
                    }

                    &mut self.buffer[..len]
                }
                Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(ref e) if e.kind() == io::ErrorKind::Interrupted => break,
                // Windows returns `ConnectionReset` if an earlier packet reached a closed port.
                Err(ref e) if e.kind() == io::ErrorKind::ConnectionReset || e.raw_os_error() == Some(WSAEMSGSIZE) => {
                    recoverable_errors += 1;
                    if recoverable_errors >= MAX_RECOVERABLE_ERRORS_PER_UPDATE {
                        break;
                    }
                    continue;
                }
                Err(e) => {
                    // Time must still advance, otherwise the client never times out if the error persists.
                    result = Err(NetcodeTransportError::IO(e));
                    break;
                }
            };

            if let Some(payload) = self.netcode_client.process_packet(packet) {
                client.process_packet(payload);
            }
        }

        self.netcode_client.update(duration);

        self.socket.postupdate();

        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use renetcode_alt::{NETCODE_KEY_BYTES, NetcodeServer, ServerAuthentication, ServerConfig, ServerResult, ServerSocketConfig};

    const TICK: Duration = Duration::from_millis(16);
    const TIMEOUT: Duration = Duration::from_secs(15);

    fn server_addr() -> SocketAddr {
        "127.0.0.1:5000".parse().unwrap()
    }

    fn client_addr() -> SocketAddr {
        "127.0.0.1:3000".parse().unwrap()
    }

    #[derive(Debug, Clone, Copy)]
    enum Mode {
        /// Exchanges packets with the server.
        Online,
        /// Returns the error once per sent packet, like Windows after sending to a closed port.
        ErrorPerSend(fn() -> io::Error),
        /// Always returns the error.
        AlwaysError(fn() -> io::Error),
    }

    /// A socket with a netcode server at the other end.
    #[derive(Debug)]
    struct TestSocket {
        server: NetcodeServer,
        incoming: Vec<Vec<u8>>,
        mode: Arc<std::sync::Mutex<Mode>>,
        pending_errors: usize,
        receive_calls: Arc<AtomicUsize>,
    }

    impl ClientSocket for TestSocket {
        fn is_encrypted(&self) -> bool {
            false
        }

        fn is_reliable(&self) -> bool {
            false
        }

        fn addr(&self) -> io::Result<SocketAddr> {
            Ok(client_addr())
        }

        fn is_closed(&mut self) -> bool {
            false
        }

        fn close(&mut self) {}

        fn preupdate(&mut self) {}

        fn try_recv(&mut self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
            self.receive_calls.fetch_add(1, Ordering::Relaxed);
            match *self.mode.lock().unwrap() {
                Mode::AlwaysError(error) => return Err(error()),
                Mode::ErrorPerSend(error) if self.pending_errors > 0 => {
                    self.pending_errors -= 1;
                    return Err(error());
                }
                _ => (),
            }
            if self.incoming.is_empty() {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            let packet = self.incoming.remove(0);
            buffer[..packet.len()].copy_from_slice(&packet);
            Ok((packet.len(), server_addr()))
        }

        fn postupdate(&mut self) {}

        fn send(&mut self, _addr: SocketAddr, packet: &[u8]) -> Result<(), NetcodeTransportError> {
            if !matches!(*self.mode.lock().unwrap(), Mode::Online) {
                self.pending_errors += 1;
                return Ok(());
            }
            let mut packet = packet.to_vec();
            match self.server.process_packet(0, client_addr(), &mut packet) {
                ServerResult::ConnectionAccepted { payload, .. } | ServerResult::ClientConnected { payload, .. } => {
                    self.incoming.push(payload.to_vec());
                }
                _ => (),
            }
            Ok(())
        }
    }

    struct TestClient {
        client: RenetClient,
        transport: NetcodeClientTransport,
        mode: Arc<std::sync::Mutex<Mode>>,
        receive_calls: Arc<AtomicUsize>,
    }

    impl TestClient {
        fn new() -> Self {
            let server = NetcodeServer::new(ServerConfig {
                current_time: Duration::ZERO,
                max_token_lifetime: 5,
                max_clients: 1,
                protocol_id: 7,
                sockets: vec![ServerSocketConfig::new(vec![server_addr()])],
                authentication: ServerAuthentication::Secure {
                    private_key: [0; NETCODE_KEY_BYTES],
                },
            });
            let mode = Arc::new(std::sync::Mutex::new(Mode::Online));
            let receive_calls = Arc::new(AtomicUsize::new(0));
            let socket = TestSocket {
                server,
                incoming: Vec::new(),
                mode: Arc::clone(&mode),
                pending_errors: 0,
                receive_calls: Arc::clone(&receive_calls),
            };
            // Has a timeout of 15 seconds.
            let authentication = ClientAuthentication::Unsecure {
                protocol_id: 7,
                client_id: 1,
                socket_id: 0,
                server_addr: server_addr(),
                user_data: None,
            };
            Self {
                client: RenetClient::new(renet_alt::ConnectionConfig::test(), false),
                transport: NetcodeClientTransport::new(Duration::ZERO, authentication, socket).unwrap(),
                mode,
                receive_calls,
            }
        }

        fn connected() -> Self {
            let mut client = Self::new();
            for _ in 0..5 {
                client.tick().unwrap();
            }
            assert!(client.transport.is_connected());
            client
        }

        fn set_mode(&self, mode: Mode) {
            *self.mode.lock().unwrap() = mode;
        }

        /// Updates the client, then sends at least one packet if it is connected.
        fn tick(&mut self) -> Result<(), NetcodeTransportError> {
            self.client.update(TICK);
            let result = self.transport.update(TICK, &mut self.client);
            self.client.send_message(renet_alt::DefaultChannel::Unreliable, vec![0; 100]);
            let _ = self.transport.send_packets(&mut self.client);
            result
        }

        /// Ticks until the client disconnects. Returns the elapsed time and number of errors before disconnecting.
        fn tick_until_disconnected(&mut self) -> (Duration, usize) {
            let mut elapsed = Duration::ZERO;
            let mut errors = 0;
            while elapsed < 2 * TIMEOUT {
                let result = self.tick();
                elapsed += TICK;
                if self.transport.is_disconnected() {
                    return (elapsed, errors);
                }
                errors += usize::from(result.is_err());
            }
            panic!("client did not time out after {elapsed:?}, with {errors} errors");
        }
    }

    fn assert_timed_out(elapsed: Duration) {
        assert!(elapsed > TIMEOUT - Duration::from_millis(500), "{elapsed:?}");
        assert!(elapsed < TIMEOUT + Duration::from_millis(500), "{elapsed:?}");
    }

    /// Windows reports `ConnectionReset` for each packet sent to a closed port, and `WSAEMSGSIZE` for datagrams larger
    /// than the buffer. Neither means that the socket is broken.
    #[test]
    fn recoverable_receive_errors_do_not_fail_update_or_delay_timeout() {
        for error in [|| io::ErrorKind::ConnectionReset.into(), || io::Error::from_raw_os_error(10040)] {
            for mut client in [TestClient::new(), TestClient::connected()] {
                client.set_mode(Mode::ErrorPerSend(error));
                let (elapsed, errors) = client.tick_until_disconnected();
                assert_timed_out(elapsed);
                assert_eq!(errors, 0);
            }
        }
    }

    #[test]
    fn persistent_socket_error_is_reported_and_client_times_out() {
        let mut client = TestClient::connected();
        client.set_mode(Mode::AlwaysError(|| io::ErrorKind::NotConnected.into()));
        let (elapsed, errors) = client.tick_until_disconnected();
        assert_timed_out(elapsed);
        assert!(errors > 0);
    }

    #[test]
    fn persistent_recoverable_error_does_not_block_update() {
        let mut client = TestClient::connected();
        client.set_mode(Mode::AlwaysError(|| io::ErrorKind::ConnectionReset.into()));
        let calls = client.receive_calls.load(Ordering::Relaxed);
        client.tick().unwrap();
        assert_eq!(
            client.receive_calls.load(Ordering::Relaxed) - calls,
            MAX_RECOVERABLE_ERRORS_PER_UPDATE
        );
    }
}
