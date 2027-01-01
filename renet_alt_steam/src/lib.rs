#![cfg_attr(docsrs, feature(doc_cfg))]

const MAX_MESSAGE_BATCH_SIZE: usize = 512;

mod client;
mod server;

/// Sends packets until one fails, and always flushes the ones already sent.
///
/// Errors such as `LimitExceeded` are temporary, and packets may be lost anyway. Closed connections are handled by the
/// `update` methods. Returns the result of the flush.
fn send_and_flush<P, E: std::fmt::Display>(
    peer: impl std::fmt::Display,
    packets: impl IntoIterator<Item = P>,
    mut send: impl FnMut(P) -> Result<(), E>,
    flush: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    for packet in packets {
        if let Err(e) = send(packet) {
            log::error!("Failed to send packet to {peer}: {e}");
            break;
        }
    }

    flush()
}

pub use client::SteamClientTransport;
pub use server::{AccessPermission, SteamServerConfig, SteamServerTransport};

#[doc(hidden)]
pub use steamworks;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flushes_sent_packets_after_send_error() {
        let mut sent = vec![];
        let mut flushed = false;
        let result = send_and_flush(
            "server",
            [1, 2, 3],
            |packet| match packet {
                2 => Err("limit exceeded"),
                _ => {
                    sent.push(packet);
                    Ok(())
                }
            },
            || {
                flushed = true;
                Ok(())
            },
        );

        assert_eq!(result, Ok(()));
        assert_eq!(sent, [1]);
        assert!(flushed);
    }

    #[test]
    fn returns_flush_error() {
        assert_eq!(
            send_and_flush("server", [1], |_| Ok(()), || Err("no connection")),
            Err("no connection")
        );
    }
}
