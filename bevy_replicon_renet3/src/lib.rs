/*!
Provides integration for [`bevy_replicon`](https://docs.rs/bevy_replicon) for [`bevy_renet3`](https://docs.rs/bevy_renet3).

# Getting started

This guide assumes that you have already read the [quick start guide](https://docs.rs/bevy_replicon#quick-start)
for `bevy_replicon`.

## Modules

Renet3 API is re-exported from this crate under [`renet3`] module. Features from `bevy_renet3` are exposed,
which also re-export the corresponding transport modules. Like in `bevy_renet3`, the netcode
transport is enabled by default.

So you don't need to include `bevy_renet3` or `renet3` in your `Cargo.toml`.

## Plugins

Add [`RepliconRenetPlugins`] along with [`RepliconPlugins`](bevy_replicon::prelude::RepliconPlugins):

```
use bevy::{prelude::*, state::app::StatesPlugin};
use bevy_replicon::prelude::*;
use bevy_replicon_renet3::RepliconRenetPlugins;

let mut app = App::new();
app.add_plugins((MinimalPlugins, StatesPlugin, RepliconPlugins, RepliconRenetPlugins));
```

Similar to Replicon, we provide `client` and `server` features. These automatically enable the corresponding
features in `bevy_replicon`.

The plugins in [`RepliconRenetPlugins`] automatically include the `renet3` plugins, so you don't need to add
them manually. When a transport feature is enabled, the netcode plugins will also be added automatically.

## Server and client creation

Just like with regular `bevy_renet3`, you need to create the
[`RenetClient`](renet3::RenetClient) and [`NetcodeClientTransport`](netcode::NetcodeClientTransport) **or**
[`RenetServer`](renet3::RenetServer) and [`NetcodeServerTransport`](netcode::NetcodeServerTransport)
resources from Renet.

This crate will automatically manage their integration with Replicon.

<div class="warning">

Never insert client and server resources in the same app, it will cause a replication loop.
See the Replicon's quick start guide for more details.

</div>

The only Replicon-specific part is channels. You need to get them from the [`RepliconChannels`](bevy_replicon::prelude::RepliconChannels) resource.
This crate provides the [`RenetChannelsExt`] extension trait to conveniently create renet channels from it:

```
use bevy::prelude::*;
use bevy_replicon::prelude::*;
use bevy_replicon_renet3::{renet3::ConnectionConfig, RenetChannelsExt};

fn init(channels: Res<RepliconChannels>) {
    let connection_config = ConnectionConfig::from_channels(
        channels.server_configs(),
        channels.client_configs(),
    );

    // Use this config for `RenetServer` or `RenetClient`
}
```

For a full example of how to initialize a server or client see examples in the repository.

<div class="warning">

Channels need to be obtained only **after** registering all replication components and remote events.

</div>

## Replicon states

The crate updates the [`ServerState`](bevy_replicon::prelude::ServerState) and
[`ClientState`](bevy_replicon::prelude::ClientState) based on the states of [`RenetServer`](renet3::RenetServer)
and [`RenetClient`](renet3::RenetServer) in [`PreUpdate`](bevy::prelude::PreUpdate).

This means that states won't be updated in schedules like [`Startup`](bevy::prelude::Startup).
As a workaround, you can directly check if Renet's resources are present.
*/
#![cfg_attr(docsrs, feature(doc_cfg))]

pub use bevy_renet3::prelude as renet3;

#[cfg(feature = "netcode")]
pub use bevy_renet3::netcode;

#[cfg(feature = "client")]
pub mod client;
pub mod common;
mod plugins;
#[cfg(feature = "server")]
pub mod server;

#[cfg(feature = "client")]
pub use client::*;
#[cfg(feature = "server")]
pub use server::*;

pub use common::*;
pub use plugins::*;
