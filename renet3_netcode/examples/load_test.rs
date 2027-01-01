//! Measures a server with many simulated clients over UDP. See `USAGE`, and use a release build.

use std::{
    collections::{BTreeMap, HashMap},
    io,
    net::{SocketAddr, UdpSocket},
    thread,
    time::{Duration, Instant, SystemTime},
};

use renet3::{Bytes, ConnectionConfig, DefaultChannel, RenetClient, RenetServer};
use renet3_netcode::{
    ClientAuthentication, ClientSocket, NativeSocket, NetcodeClientTransport, NetcodeServerTransport, NetcodeTransportError,
    ServerAuthentication, ServerSetupConfig,
};

const USAGE: &str = "\
Usage: load_test local [OPTIONS]
       load_test server [LISTEN_ADDR] [OPTIONS]
       load_test clients [SERVER_ADDR] [OPTIONS]

`local` runs both on the same machine. Use the same options for the server and the clients.
Connections are not authenticated, so only open the port to trusted machines.

Options:
  --clients N      number of clients (default 256)
  --hz N           ticks per second of the server and clients (default 30)
  --state N        bytes of unreliable state sent to each client per tick (default 5000)
  --input N        bytes of unreliable input sent by each client per tick (default 60)
  --event N        bytes of a reliable message sent to all clients 10 times per second (default 50)
  --seconds N      duration of the measurement (default 10)
  --recv-buffer N  receive buffer of the server's socket in bytes, 0 for the system's default (default 4194304)
  --loss N         percentage of packets that clients drop, in each direction (default 0)
  --burst          send the inputs of all clients at the same time, instead of spreading them over the tick";

/// Larger unreliable messages are sliced, and lost if any of their slices is lost.
const STATE_MESSAGE_BYTES: usize = 1000;
/// Messages start with the tick in which they were sent.
const TICK_BYTES: usize = 8;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone)]
struct Options {
    clients: usize,
    hz: u32,
    state: usize,
    input: usize,
    event: usize,
    seconds: u32,
    recv_buffer: usize,
    loss: f64,
    burst: bool,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        fn value<T: std::str::FromStr>(name: &str, args: &mut impl Iterator<Item = String>) -> Result<T, String> {
            let value = args.next().ok_or(format!("{name} needs a value"))?;
            value.parse().map_err(|_| format!("invalid value for {name}: {value}"))
        }

        let mut options = Self {
            clients: 256,
            hz: 30,
            state: 5000,
            input: 60,
            event: 50,
            seconds: 10,
            recv_buffer: 4 * 1024 * 1024,
            loss: 0.0,
            burst: false,
        };
        while let Some(name) = args.next() {
            match name.as_str() {
                "--clients" => options.clients = value(&name, &mut args)?,
                "--hz" => options.hz = value(&name, &mut args)?,
                "--state" => options.state = value(&name, &mut args)?,
                "--input" => options.input = value(&name, &mut args)?,
                "--event" => options.event = value(&name, &mut args)?,
                "--seconds" => options.seconds = value(&name, &mut args)?,
                "--recv-buffer" => options.recv_buffer = value(&name, &mut args)?,
                "--loss" => options.loss = value(&name, &mut args)?,
                "--burst" => options.burst = true,
                _ => return Err(format!("unknown option {name}")),
            }
        }
        if !(1..=1024).contains(&options.clients) || options.hz == 0 || options.seconds == 0 || !(0.0..=100.0).contains(&options.loss) {
            return Err("clients must be 1 to 1024, hz and seconds at least 1, and loss 0 to 100".into());
        }
        Ok(options)
    }

    fn tick(&self) -> Duration {
        Duration::from_secs(1) / self.hz
    }

    fn state_messages(&self) -> usize {
        self.state.div_ceil(STATE_MESSAGE_BYTES)
    }

    fn connection_config(&self) -> ConnectionConfig {
        ConnectionConfig::test()
    }
}

fn main() {
    // Each disconnected client logs an error, set `RUST_LOG` to see all logs.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("renet3_netcode=warn")).init();
    if let Err(e) = run(std::env::args().skip(1)) {
        eprintln!("Error: {e}\n\n{USAGE}");
        std::process::exit(1);
    }
}

fn run(mut args: impl Iterator<Item = String>) -> Result<(), Box<dyn std::error::Error>> {
    let mode = args.next().ok_or("missing mode")?;
    match mode.as_str() {
        "local" => {
            let options = Options::parse(args)?;
            let socket = UdpSocket::bind("127.0.0.1:0")?;
            let addr = socket.local_addr()?;
            let client_options = options.clone();
            let clients = thread::spawn(move || run_clients(addr, &client_options).map_err(|e| e.to_string()));
            run_server(socket, &options)?;
            clients.join().map_err(|_| "the clients panicked")??;
        }
        "server" => {
            let addr: SocketAddr = args.next().ok_or("missing listen address")?.parse()?;
            run_server(UdpSocket::bind(addr)?, &Options::parse(args)?)?;
        }
        "clients" => {
            let addr: SocketAddr = args.next().ok_or("missing server address")?.parse()?;
            run_clients(addr, &Options::parse(args)?)?;
        }
        _ => return Err(format!("unknown mode {mode}").into()),
    }
    Ok(())
}

fn unix_time() -> Duration {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap()
}

fn sleep_until(time: Instant) {
    thread::sleep(time.saturating_duration_since(Instant::now()));
}

fn new_message(tick: u64, len: usize) -> Bytes {
    let mut message = vec![0; len.max(TICK_BYTES)];
    message[..TICK_BYTES].copy_from_slice(&tick.to_le_bytes());
    message.into()
}

/// Counts messages that are sent in each tick, and how many are missing.
#[derive(Debug, Default, Clone)]
struct Delivery {
    ticks: Option<(u64, u64)>,
    received: u64,
}

impl Delivery {
    fn receive(&mut self, message: &[u8]) {
        let Some(tick) = message.first_chunk::<TICK_BYTES>() else { return };
        let tick = u64::from_le_bytes(*tick);
        let (first, last) = self.ticks.unwrap_or((tick, tick));
        self.ticks = Some((first.min(tick), last.max(tick)));
        self.received += 1;
    }

    /// Returns how many messages were sent between the first and last received tick.
    fn expected(&self, messages_per_tick: usize) -> u64 {
        self.ticks.map_or(0, |(first, last)| (last - first + 1) * messages_per_tick as u64)
    }
}

fn print_delivery<'a>(name: &str, deliveries: impl Iterator<Item = &'a Delivery>, messages_per_tick: usize) {
    let (received, expected) = deliveries.fold((0, 0), |(received, expected), delivery| {
        (received + delivery.received, expected + delivery.expected(messages_per_tick))
    });
    if expected > 0 {
        let percent = received as f64 / expected as f64 * 100.0;
        println!("{name} received: {percent:.2}% ({received} of {expected})");
    }
}

fn print_times(name: &str, times: &mut [Duration], tick: Duration) {
    times.sort_unstable();
    let ms = |percentile: usize| times[(times.len() - 1) * percentile / 100].as_secs_f64() * 1000.0;
    let share = ms(50) / tick.as_secs_f64() / 10.0;
    println!(
        "{name}: median {:.2} ms ({share:.0}% of a tick), p99 {:.2} ms, max {:.2} ms",
        ms(50),
        ms(99),
        ms(100)
    );
}

fn run_server(socket: UdpSocket, options: &Options) -> Result<(), Box<dyn std::error::Error>> {
    let tick_duration = options.tick();
    let addr = socket.local_addr()?;
    let socket = NativeSocket::new(socket)?;
    if options.recv_buffer > 0 {
        socket.set_recv_buffer_size(options.recv_buffer)?;
    }
    println!("Server listening on {addr}, receive buffer: {} bytes", socket.recv_buffer_size()?);

    let mut server = RenetServer::new(options.connection_config());
    let config = ServerSetupConfig {
        current_time: unix_time(),
        max_token_lifetime: 300,
        max_clients: options.clients,
        protocol_id: 0,
        socket_addresses: vec![vec![addr]],
        authentication: ServerAuthentication::Unsecure,
    };
    let mut transport = NetcodeServerTransport::new(config, socket)?;

    // Wait for the clients
    let mut last_time = Instant::now();
    let mut next_tick = last_time;
    let mut first_connection = None;
    while server.connected_clients() < options.clients {
        next_tick += tick_duration;
        sleep_until(next_tick);
        let now = Instant::now();
        server.update(now - last_time);
        // Errors of single clients are handled by the transport.
        let _ = transport.update(now - last_time, &mut server);
        transport.send_packets(&mut server);
        last_time = now;
        if server.connected_clients() > 0 && now - *first_connection.get_or_insert(now) > CONNECT_TIMEOUT {
            break;
        }
    }
    println!("{} of {} clients connected", server.connected_clients(), options.clients);

    let num_ticks = options.hz as usize * options.seconds as usize;
    let mut receive_times = Vec::with_capacity(num_ticks);
    let mut send_times = Vec::with_capacity(num_ticks);
    let mut late_ticks = 0;
    let mut inputs: HashMap<u64, Delivery> = HashMap::new();
    let event_interval = (options.hz as u64 / 10).max(1);
    let (mut upload, mut upload_samples) = (0.0, 0u32);
    for tick in 0..num_ticks as u64 {
        next_tick += tick_duration;
        if next_tick < Instant::now() {
            late_ticks += 1;
        }
        sleep_until(next_tick);

        let start = Instant::now();
        server.update(start - last_time);
        let _ = transport.update(start - last_time, &mut server);
        last_time = start;
        receive_times.push(start.elapsed());

        let mut remaining = options.state;
        let mut state = Vec::with_capacity(options.state_messages());
        while remaining > 0 {
            let len = remaining.min(STATE_MESSAGE_BYTES);
            state.push(new_message(tick, len));
            remaining -= len;
        }
        for client_id in server.clients_id() {
            while let Some(message) = server.receive_message(client_id, DefaultChannel::Unreliable) {
                inputs.entry(client_id).or_default().receive(&message);
            }
            for message in &state {
                server.send_message(client_id, DefaultChannel::Unreliable, message.clone());
            }
        }
        if options.event > 0 && tick % event_interval == 0 {
            server.broadcast_message(DefaultChannel::ReliableOrdered, new_message(tick / event_interval, options.event));
        }

        let start = Instant::now();
        transport.send_packets(&mut server);
        send_times.push(start.elapsed());

        if tick % options.hz as u64 == options.hz as u64 - 1 {
            upload += server
                .clients_id()
                .into_iter()
                .filter_map(|id| server.network_info(id).ok())
                .map(|info| info.bytes_sent_per_second)
                .sum::<f64>();
            upload_samples += 1;
        }
    }

    println!("\n== Server, {} Hz, {} seconds", options.hz, options.seconds);
    print_times("Receive", &mut receive_times, tick_duration);
    print_times("Send", &mut send_times, tick_duration);
    println!("Ticks started late: {late_ticks} of {num_ticks}");
    println!(
        "Upload, without packet headers: {:.0} Mbit/s",
        upload / upload_samples as f64 * 8.0 / 1e6
    );
    print_delivery("Inputs", inputs.values(), 1);
    println!("Clients still connected: {}", server.connected_clients());
    transport.disconnect_all(&mut server);
    Ok(())
}

/// Drops packets to simulate a bad network.
#[derive(Debug)]
struct LossySocket {
    socket: NativeSocket,
    /// From 0 to 1.
    loss: f64,
    random_state: u64,
}

impl LossySocket {
    fn drop_packet(&mut self) -> bool {
        // xorshift64, the state must not be 0
        self.random_state ^= self.random_state << 13;
        self.random_state ^= self.random_state >> 7;
        self.random_state ^= self.random_state << 17;
        ((self.random_state >> 11) as f64 / (1u64 << 53) as f64) < self.loss
    }
}

impl ClientSocket for LossySocket {
    fn is_encrypted(&self) -> bool {
        ClientSocket::is_encrypted(&self.socket)
    }

    fn is_reliable(&self) -> bool {
        ClientSocket::is_reliable(&self.socket)
    }

    fn addr(&self) -> io::Result<SocketAddr> {
        ClientSocket::addr(&self.socket)
    }

    fn is_closed(&mut self) -> bool {
        ClientSocket::is_closed(&mut self.socket)
    }

    fn close(&mut self) {
        ClientSocket::close(&mut self.socket);
    }

    fn preupdate(&mut self) {
        ClientSocket::preupdate(&mut self.socket);
    }

    fn try_recv(&mut self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        loop {
            let received = ClientSocket::try_recv(&mut self.socket, buffer)?;
            if !self.drop_packet() {
                return Ok(received);
            }
        }
    }

    fn postupdate(&mut self) {
        ClientSocket::postupdate(&mut self.socket);
    }

    fn send(&mut self, addr: SocketAddr, packet: &[u8]) -> Result<(), NetcodeTransportError> {
        if self.drop_packet() {
            return Ok(());
        }
        ClientSocket::send(&mut self.socket, addr, packet)
    }
}

struct Client {
    client: RenetClient,
    transport: NetcodeClientTransport,
    last_update: Instant,
    was_connected: bool,
    state: Delivery,
    events: Delivery,
    rtt: f64,
}

impl Client {
    fn new(id: u64, server_addr: SocketAddr, options: &Options) -> Result<Self, Box<dyn std::error::Error>> {
        let bind_addr = if server_addr.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
        let socket = LossySocket {
            socket: NativeSocket::new(UdpSocket::bind(bind_addr)?)?,
            loss: options.loss / 100.0,
            random_state: (id + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15),
        };
        let authentication = ClientAuthentication::Unsecure {
            socket_id: 0,
            server_addr,
            client_id: id,
            user_data: None,
            protocol_id: 0,
        };
        Ok(Self {
            client: RenetClient::new(options.connection_config(), false),
            transport: NetcodeClientTransport::new(unix_time(), authentication, socket)?,
            last_update: Instant::now(),
            was_connected: false,
            state: Delivery::default(),
            events: Delivery::default(),
            rtt: 0.0,
        })
    }

    fn update(&mut self, tick: u64, input_len: usize) {
        if self.transport.is_disconnected() {
            return;
        }
        let now = Instant::now();
        let duration = now - self.last_update;
        self.last_update = now;

        self.client.update(duration);
        // Errors either are temporary, or make the connection time out.
        let _ = self.transport.update(duration, &mut self.client);
        while let Some(message) = self.client.receive_message(DefaultChannel::Unreliable) {
            self.state.receive(&message);
        }
        while let Some(message) = self.client.receive_message(DefaultChannel::ReliableOrdered) {
            self.events.receive(&message);
        }
        if self.client.is_connected() {
            self.was_connected = true;
            self.rtt = self.client.rtt();
            if input_len > 0 {
                self.client.send_message(DefaultChannel::Unreliable, new_message(tick, input_len));
            }
        }
        let _ = self.transport.send_packets(&mut self.client);
    }
}

/// Runs until the server disconnects all clients.
fn run_clients(server_addr: SocketAddr, options: &Options) -> Result<(), Box<dyn std::error::Error>> {
    // Precision of the time at which each client sends its input
    const GROUPS: u32 = 16;
    let mut clients = (0..options.clients as u64)
        .map(|id| Client::new(id, server_addr, options))
        .collect::<Result<Vec<_>, _>>()?;
    let group_size = clients.len().div_ceil(GROUPS as usize);

    let mut next_tick = Instant::now();
    let mut tick = 0;
    while clients.iter().any(|client| !client.transport.is_disconnected()) {
        next_tick += options.tick();
        for (group, clients) in clients.chunks_mut(group_size).enumerate() {
            if !options.burst {
                sleep_until(next_tick + options.tick() * group as u32 / GROUPS);
            } else if group == 0 {
                sleep_until(next_tick);
            }
            for client in clients {
                client.update(tick, options.input);
            }
        }
        tick += 1;
    }

    let connected: Vec<_> = clients.iter().filter(|client| client.was_connected).collect();
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    for client in &clients {
        let reason = client
            .transport
            .disconnect_reason()
            .map_or("unknown".into(), |reason| reason.to_string());
        *reasons.entry(reason).or_default() += 1;
    }

    println!("\n== Clients, {}% simulated loss in each direction", options.loss);
    print_delivery("State", connected.iter().map(|client| &client.state), options.state_messages());
    print_delivery("Events", connected.iter().map(|client| &client.events), 1);
    if !connected.is_empty() {
        let rtt = connected.iter().map(|client| client.rtt).sum::<f64>() / connected.len() as f64;
        println!("Average round trip, includes waiting for ticks: {:.1} ms", rtt * 1000.0);
    }
    for (reason, count) in reasons {
        println!("Disconnected: {count} ({reason})");
    }
    Ok(())
}
