use std::{
    net::{SocketAddr, UdpSocket},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant, SystemTime},
};

use renet3::{ConnectionConfig, DefaultChannel, RenetClient};
use renet3_netcode::{ClientAuthentication, ClientSocket, NativeSocket, NetcodeClientTransport};

fn main() {
    env_logger::builder().filter_level(log::LevelFilter::Info).init();

    // Wait for connection info.
    // - Using an entire `tokio` runtime for this is heavy-handed, but `reqwest` requires it.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server_addr = runtime.block_on(fetch_server_address("http://127.0.0.1:4433/native")).unwrap();

    // Set up the client.
    println!("Type to enter a message.");

    let client_socket = NativeSocket::new(UdpSocket::bind("127.0.0.1:0").unwrap()).unwrap();
    let current_time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap();
    let client_id = current_time.as_millis() as u64;
    let authentication = ClientAuthentication::Unsecure {
        socket_id: 0, // Socket id 0 for native sockets in this example.
        server_addr,
        client_id,
        user_data: None,
        protocol_id: 0,
    };

    let mut client = RenetClient::new(ConnectionConfig::test(), client_socket.is_reliable());
    let mut transport = NetcodeClientTransport::new(current_time, authentication, client_socket).unwrap();

    // Run the client
    let stdin_channel: Receiver<String> = spawn_stdin_channel();
    let mut last_updated = Instant::now();
    loop {
        let now = Instant::now();
        let duration = now - last_updated;
        last_updated = now;

        client.update(duration);
        transport.update(duration, &mut client).unwrap();

        if client.is_connected() {
            match stdin_channel.try_recv() {
                Ok(text) => {
                    let _ = client.send_message(DefaultChannel::ReliableUnordered, text.as_bytes().to_vec());
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => panic!("Channel disconnected"),
            }

            while let Some(text) = client.receive_message(DefaultChannel::ReliableUnordered) {
                let text = String::from_utf8(text.into()).unwrap();
                println!("{}", text);
            }
        }

        transport.send_packets(&mut client).unwrap();
        thread::sleep(Duration::from_millis(50));
    }
}

async fn fetch_server_address(url: &str) -> Result<SocketAddr, reqwest::Error> {
    reqwest::get(url).await?.json::<SocketAddr>().await
}

fn spawn_stdin_channel() -> Receiver<String> {
    let (tx, rx) = mpsc::channel::<String>();
    thread::spawn(move || {
        loop {
            let mut buffer = String::new();
            std::io::stdin().read_line(&mut buffer).unwrap();
            tx.send(buffer.trim_end().to_string()).unwrap();
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    async fn request_with_response(body: &'static str) -> Result<SocketAddr, reqwest::Error> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 512];
            while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                let n = stream.read(&mut buffer).unwrap();
                assert_ne!(n, 0, "HTTP request ended before its headers");
                request.extend_from_slice(&buffer[..n]);
            }
            assert!(request.starts_with(b"GET /native HTTP/1.1\r\n"));
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        });
        let result = tokio::time::timeout(Duration::from_secs(5), fetch_server_address(&format!("http://{address}/native")))
            .await
            .expect("HTTP request timed out");
        server.join().unwrap();
        result
    }

    #[tokio::test]
    async fn retrieves_server_address_and_rejects_invalid_json() {
        assert_eq!(
            request_with_response("\"127.0.0.1:4321\"").await.unwrap(),
            "127.0.0.1:4321".parse().unwrap()
        );
        assert!(request_with_response("not json").await.is_err());
    }
}
