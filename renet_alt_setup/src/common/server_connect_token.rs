use renet_alt_netcode::{ConnectToken, NetcodeError, ServerCertHash};
use serde::{Deserialize, Serialize};
use serde_with::{Bytes, serde_as};

//-------------------------------------------------------------------------------------------------------------------

pub fn connect_token_to_bytes(connect_token: &ConnectToken) -> Result<Vec<u8>, std::io::Error> {
    let mut bytes = Vec::<u8>::with_capacity(std::mem::size_of::<ConnectToken>());
    connect_token.write(&mut bytes)?;
    Ok(bytes)
}

//-------------------------------------------------------------------------------------------------------------------

pub fn connect_token_from_bytes(connect_token_bytes: &[u8]) -> Result<ConnectToken, NetcodeError> {
    ConnectToken::read(&mut &connect_token_bytes[..])
}

//-------------------------------------------------------------------------------------------------------------------

/// A token that a client can use to connect to a renet_alt server.
///
/// Produced by `ConnectMetas::new_connect_token` and consumed by `ClientConnectPack::new`.
//todo: how to serialize the connect token more directly to reduce allocations?
#[serde_as]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ServerConnectToken {
    Native {
        /// A renet_alt [`ConnectToken`].
        #[serde_as(as = "Bytes")]
        token: Vec<u8>,
    },
    /// WebTransport
    //todo: consider making this more flexible in case you don't want the cert hash workflow
    WasmWt {
        /// A renet_alt [`ConnectToken`].
        #[serde_as(as = "Bytes")]
        token: Vec<u8>,
        /// Cert hashes for connecting to self-signed servers.
        cert_hashes: Vec<ServerCertHash>,
    },
    /// WebSocket
    #[cfg(feature = "ws_tokens")]
    WasmWs {
        /// A renet_alt [`ConnectToken`].
        #[serde_as(as = "Bytes")]
        token: Vec<u8>,
        /// Url for connecting to websocket server.
        url: url::Url,
    },
    #[cfg(feature = "memory_transport")]
    #[serde(skip)]
    Memory {
        /// A renet_alt [`ConnectToken`].
        token: Vec<u8>,
        /// In-memory channel the client will use to talk to the renet_alt server.
        client: renet_alt_netcode::MemorySocketClient,
    },
}

impl Default for ServerConnectToken {
    fn default() -> Self {
        Self::Native { token: vec![] }
    }
}

#[cfg(test)]
mod tests {
    use super::ServerConnectToken;

    #[test]
    fn native_token_json_representation() {
        let token = ServerConnectToken::Native { token: vec![0, 1, 255] };
        let json = serde_json::to_string(&token).unwrap();
        assert_eq!(json, r#"{"Native":{"token":[0,1,255]}}"#);
        let ServerConnectToken::Native { token } = serde_json::from_str(&json).unwrap() else {
            panic!("unexpected token type");
        };
        assert_eq!(token, [0, 1, 255]);
    }

    #[cfg(feature = "ws_tokens")]
    #[test]
    fn websocket_token_json_representation() {
        let json = r#"{"WasmWs":{"token":[0,1,255],"url":"wss://example.com/"}}"#;
        let token: ServerConnectToken = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_string(&token).unwrap(), json);
    }
}

//-------------------------------------------------------------------------------------------------------------------
