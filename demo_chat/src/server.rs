use std::{
    collections::HashMap,
    io,
    net::UdpSocket,
    time::{Duration, SystemTime},
};

use renet3::{ClientId, ConnectionConfig, DefaultChannel, RenetServer, ServerEvent};
use renet3_netcode::{NativeSocket, NetcodeServerTransport, ServerAuthentication, ServerSetupConfig};
use renet3_visualizer::RenetServerVisualizer;

use crate::{ClientMessages, Message, PROTOCOL_ID, ServerMessages, Username};
use bincode::Options;
use log::info;

pub const SYSTEM_MESSAGE_CLIENT_ID: ClientId = 0;
pub const HOST_CLIENT_ID: ClientId = 1;

pub struct ChatServer {
    pub server: RenetServer,
    pub transport: NetcodeServerTransport,
    pub usernames: HashMap<ClientId, String>,
    pub messages: Vec<Message>,
    pub visualizer: RenetServerVisualizer<240>,
}

impl ChatServer {
    pub fn new(host_username: String) -> Self {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let current_time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap();
        let server_config = ServerSetupConfig {
            current_time,
            max_token_lifetime: 5,
            max_clients: 64,
            protocol_id: PROTOCOL_ID,
            socket_addresses: vec![vec![socket.local_addr().unwrap()]],
            authentication: ServerAuthentication::Unsecure,
        };

        let transport = NetcodeServerTransport::new(server_config, NativeSocket::new(socket).unwrap()).unwrap();

        let server: RenetServer = RenetServer::new(ConnectionConfig::test());

        let mut usernames = HashMap::new();
        usernames.insert(HOST_CLIENT_ID, host_username);

        Self {
            server,
            transport,
            usernames,
            messages: vec![],
            visualizer: RenetServerVisualizer::default(),
        }
    }

    pub fn update(&mut self, duration: Duration) -> Result<(), io::Error> {
        self.server.update(duration);
        self.transport.update(duration, &mut self.server).unwrap();

        self.visualizer.update(&self.server);

        while let Some(event) = self.server.get_event() {
            match event {
                ServerEvent::ClientConnected { client_id } => {
                    let user_data = self.transport.user_data(client_id).unwrap();
                    self.visualizer.add_client(client_id);
                    let username = Username::from_user_data(&user_data).0;
                    self.usernames.insert(client_id, username.clone());
                    let message = bincode::options()
                        .serialize(&ServerMessages::ClientConnected { client_id, username })
                        .unwrap();
                    self.server.broadcast_message(DefaultChannel::ReliableOrdered, message);
                    let init_message = ServerMessages::InitClient {
                        usernames: self.usernames.clone(),
                    };
                    let init_message = bincode::options().serialize(&init_message).unwrap();
                    self.server.send_message(client_id, DefaultChannel::ReliableOrdered, init_message);
                }
                ServerEvent::ClientDisconnected { client_id, reason: _ } => {
                    self.visualizer.remove_client(client_id);
                    self.usernames.remove(&client_id);
                    let message = bincode::options()
                        .serialize(&ServerMessages::ClientDisconnected { client_id })
                        .unwrap();
                    self.server.broadcast_message(DefaultChannel::ReliableOrdered, message);
                }
            }
        }

        for client_id in self.server.clients_id() {
            while let Some(message) = self.server.receive_message(client_id, DefaultChannel::ReliableOrdered) {
                if let Ok(message) = bincode::options().deserialize::<ClientMessages>(&message) {
                    info!("Received message from client {}: {:?}", client_id, message);
                    match message {
                        ClientMessages::Text(text) => self.receive_message(client_id, text),
                    }
                }
            }
        }

        self.transport.send_packets(&mut self.server);

        Ok(())
    }

    pub fn receive_message(&mut self, client_id: ClientId, text: String) {
        let message = Message::new(client_id, text);
        self.messages.push(message.clone());
        let message = bincode::options().serialize(&ServerMessages::ClientMessage(message)).unwrap();
        self.server.broadcast_message(DefaultChannel::ReliableOrdered, message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use renet3::RenetClient;
    use renet3_netcode::{ClientAuthentication, NetcodeClientTransport};
    use std::time::Instant;

    #[test]
    fn client_connects_and_exchanges_chat_messages() {
        let mut server = ChatServer::new("Host".into());
        let address = server.transport.addresses()[0];
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap();
        let client_id = 42;
        let authentication = ClientAuthentication::Unsecure {
            socket_id: 0,
            server_addr: address,
            client_id,
            user_data: Some(Username("Alice".into()).to_netcode_user_data()),
            protocol_id: PROTOCOL_ID,
        };
        let mut transport = NetcodeClientTransport::new(now, authentication, NativeSocket::new(socket).unwrap()).unwrap();
        let mut client = RenetClient::new(ConnectionConfig::test(), false);
        let mut sent = false;
        let mut initialized = false;
        let mut received = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        let tick = Duration::from_millis(10);

        while !received {
            assert!(Instant::now() < deadline, "chat exchange timed out");
            client.update(tick);
            transport.update(tick, &mut client).unwrap();
            while let Some(bytes) = client.receive_message(DefaultChannel::ReliableOrdered) {
                match bincode::options().deserialize::<ServerMessages>(&bytes).unwrap() {
                    ServerMessages::InitClient { usernames } => {
                        assert_eq!(usernames.get(&client_id).map(String::as_str), Some("Alice"));
                        initialized = true;
                    }
                    ServerMessages::ClientMessage(message) => {
                        assert_eq!(message.client_id, client_id);
                        assert_eq!(message.text, "Hello");
                        received = true;
                    }
                    _ => {}
                }
            }
            if initialized && !sent {
                let message = bincode::options().serialize(&ClientMessages::Text("Hello".into())).unwrap();
                client.send_message(DefaultChannel::ReliableOrdered, message);
                sent = true;
            }
            transport.send_packets(&mut client).unwrap();
            server.update(tick).unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(server.messages.last().unwrap().text, "Hello");
    }
}
