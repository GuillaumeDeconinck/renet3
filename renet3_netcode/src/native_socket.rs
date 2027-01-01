use std::net::{SocketAddr, UdpSocket};

use socket2::SockRef;

use super::{ClientSocket, NetcodeError, NetcodeTransportError, ServerSocket};

/// Implementation of [`ServerSocket`] for `UdpSockets`.
#[derive(Debug)]
pub struct NativeSocket {
    socket: UdpSocket,
}

impl NativeSocket {
    /// Makes a new native socket.
    pub fn new(socket: UdpSocket) -> Result<Self, NetcodeError> {
        socket.set_nonblocking(true)?;
        Ok(Self { socket })
    }

    /// Returns the size of the socket's receive buffer in bytes, as reported by the operating system.
    ///
    /// Linux reports twice the size that was set, since it also uses the buffer for bookkeeping.
    pub fn recv_buffer_size(&self) -> std::io::Result<usize> {
        SockRef::from(&self.socket).recv_buffer_size()
    }

    /// Sets the size of the socket's receive buffer in bytes.
    ///
    /// Packets that arrive between two updates wait in this buffer, and are lost when it is full. A server with many clients
    /// needs more than the default of most systems. For example, the usual default on Linux only fits about 220 small packets.
    ///
    /// Linux silently limits the size to `net.core.rmem_max`, and other systems may return an error. Returns the new size,
    /// see [`Self::recv_buffer_size`].
    pub fn set_recv_buffer_size(&self, bytes: usize) -> std::io::Result<usize> {
        SockRef::from(&self.socket).set_recv_buffer_size(bytes)?;
        let size = self.recv_buffer_size()?;
        if size < bytes {
            log::warn!("The system limited the receive buffer to {size} bytes instead of {bytes}");
        }
        Ok(size)
    }
}

impl ServerSocket for NativeSocket {
    fn is_encrypted(&self) -> bool {
        false
    }
    fn is_reliable(&self) -> bool {
        false
    }

    fn addr(&self) -> std::io::Result<SocketAddr> {
        self.socket.local_addr()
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
        self.socket.recv_from(buffer)
    }

    fn postupdate(&mut self) {}

    fn send(&mut self, addr: SocketAddr, packet: &[u8]) -> Result<(), NetcodeTransportError> {
        self.socket.send_to(packet, addr)?;
        Ok(())
    }
}

impl ClientSocket for NativeSocket {
    fn is_encrypted(&self) -> bool {
        false
    }
    fn is_reliable(&self) -> bool {
        false
    }

    fn addr(&self) -> std::io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    fn is_closed(&mut self) -> bool {
        false
    }

    fn close(&mut self) {}
    fn preupdate(&mut self) {}

    fn try_recv(&mut self, buffer: &mut [u8]) -> std::io::Result<(usize, SocketAddr)> {
        self.socket.recv_from(buffer)
    }

    fn postupdate(&mut self) {}

    fn send(&mut self, addr: SocketAddr, packet: &[u8]) -> Result<(), NetcodeTransportError> {
        self.socket.send_to(packet, addr)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_receive_buffer_size() {
        // Below the default limits of all systems
        const SIZE: usize = 64 * 1024;
        let socket = NativeSocket::new(UdpSocket::bind("127.0.0.1:0").unwrap()).unwrap();

        let size = socket.set_recv_buffer_size(SIZE).unwrap();

        assert!(size == SIZE || size == 2 * SIZE, "{size}");
        assert_eq!(socket.recv_buffer_size().unwrap(), size);
    }
}
