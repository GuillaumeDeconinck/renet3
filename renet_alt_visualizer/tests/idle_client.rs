use renet_alt::{ConnectionConfig, RenetClient};
use renet_alt_visualizer::RenetClientVisualizer;
use std::time::Duration;

/// All values of an idle client are zero, so its graphs have an empty range.
#[test]
fn draws_graphs_of_idle_client() {
    let mut client = RenetClient::new(ConnectionConfig::test(), false);
    let mut visualizer = RenetClientVisualizer::<5>::new(Default::default());
    client.update(Duration::from_millis(16));
    visualizer.add_network_info(client.network_info());

    let ctx = egui::Context::default();
    // Windows are only painted after a first pass that measures them.
    for _ in 0..2 {
        let mut output = ctx.run_ui(Default::default(), |ui| visualizer.show_window(ui.ctx()));
        // Nothing renders the textures, and egui panics if they are dropped without being handled.
        output.textures_delta.clear();
    }
}
