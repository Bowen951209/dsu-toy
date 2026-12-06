use std::{
    net::SocketAddr,
    str::FromStr,
    sync::OnceLock,
    time::{Duration, Instant},
};

use bevy::{prelude::*, time::common_conditions::on_timer};
use bevy_egui::{egui::TextEdit, prelude::*};
use dsu_toy::{GamepadModel, dsu::DsuThread};
use fusion_ahrs::Vector;
use pad_motion::{client::ClientEvent, protocol::ControllerData};

#[derive(Component)]
struct Ahrs(fusion_ahrs::Ahrs);

#[derive(Resource)]
struct DsuClient {
    inner: dsu_toy::dsu::DsuClient,
    ever_received: OnceLock<()>,
    last_received_instant: Option<Instant>,
    last_motion_timestamp: Option<u64>,
    last_data: Option<ControllerData>,
    receive_timeout: bool,
}

impl DsuClient {
    fn new(inner: dsu_toy::dsu::DsuClient) -> Self {
        Self {
            inner,
            ever_received: OnceLock::new(),
            last_received_instant: None,
            last_motion_timestamp: None,
            last_data: None,
            receive_timeout: false,
        }
    }

    fn ever_received(&self) -> bool {
        self.ever_received.get().is_some()
    }

    fn update_last_state(&mut self, data: ControllerData) {
        self.last_data = Some(data);
        self.last_motion_timestamp = Some(data.motion_data_timestamp);
        self.last_received_instant = Some(Instant::now());
        self.receive_timeout = false;
    }

    fn receive_timeout(&mut self) {
        self.receive_timeout = true;
        self.last_motion_timestamp = None;
        self.last_received_instant = None;
    }
}

#[derive(Resource)]
struct GuiState {
    dsu_addr_text: String,
    should_run_client: bool,
    button_clicked: bool,
}

fn main() {
    App::new()
        .add_plugins(dsu_toy::BasePlugin)
        .add_systems(Startup, insert_gui_resource)
        .add_systems(PostStartup, insert_to_gamepad)
        .add_systems(
            Update,
            (
                open_or_close_dsu_client.run_if(gui_button_clicked),
                sync_ahrs_to_transform,
            ),
        )
        .add_systems(
            Update,
            (
                request_dsu_data.run_if(on_timer(Duration::from_secs(1))),
                handle_motion_data,
                client_timeout_check,
            )
                .run_if(resource_exists::<DsuClient>),
        )
        .add_systems(EguiPrimaryContextPass, gui)
        .run();
}

fn insert_gui_resource(mut commands: Commands) {
    commands.insert_resource(GuiState {
        dsu_addr_text: "127.0.0.1:26760".to_string(),
        should_run_client: false,
        button_clicked: false,
    });
}

// TODO: we can have multiple gamepad models
fn insert_to_gamepad(mut commands: Commands, query: Query<Entity, With<GamepadModel>>) {
    debug!("Inserting AHRS to the gamepad.");

    let entity = query.single().expect("No single GamepadModel");

    commands
        .entity(entity)
        .insert(Ahrs(fusion_ahrs::Ahrs::new()));
}

fn open_or_close_dsu_client(
    mut commands: Commands,
    mut gui_state: ResMut<GuiState>,
    mut ahrs: Query<&mut Ahrs>,
) {
    if gui_state.should_run_client {
        let Ok(addr) = SocketAddr::from_str(&gui_state.dsu_addr_text)
            .inspect_err(|err| error!("Invalid address string: {err}"))
        else {
            gui_state.should_run_client = false;
            return;
        };

        match DsuThread::start_client(addr) {
            Ok(client) => commands.insert_resource(DsuClient::new(client)),
            Err(err) => error!("Failed to start DSU client: {err}"),
        }
    } else {
        ahrs.single_mut().unwrap().0.restart();
        commands.remove_resource::<DsuClient>();
    }
}

fn request_dsu_data(client: Res<DsuClient>) {
    trace!("client requesting data");
    if let Err(err) = client.inner.request_data(0) {
        error!("Error requesting DSU data: {err}");
    }
}

fn handle_motion_data(
    mut query: Query<&mut Ahrs, With<GamepadModel>>,
    mut client: ResMut<DsuClient>,
) {
    let mut ahrs = query.single_mut().unwrap();

    while let Some(event) = client.inner.next_event() {
        if let ClientEvent::ControllerDataChanged {
            controller_info,
            controller_data,
        } = event
            && controller_info.slot == 0
        {
            client
                .ever_received
                .get_or_init(|| info!("received first data from the DSU server"));
            if client.receive_timeout {
                info!("re-receiving data from the DSU server");
            }

            match client.last_motion_timestamp {
                Some(last_ts) => {
                    // micro seconds to seconds
                    let dt = (controller_data.motion_data_timestamp - last_ts) as f32 / 1e6;
                    feed_to_ahrs(ahrs.as_mut(), controller_data, dt);
                }

                // Skip the first data because we could not calculate delta time.
                None if client.ever_received() => {
                    debug!("first sample, skip update ahrs for this one")
                }
                None => debug!("first sample after re-receiving, skip update ahrs for this one"),
            }

            client.update_last_state(controller_data);
        } else {
            debug!("ignoring DSU event: {:?}", event);
        }
    }
}

fn feed_to_ahrs(ahrs: &mut Ahrs, data: ControllerData, dt: f32) {
    // Be very careful about the coordinate transformations. I'm not even confident if this
    // is correct.

    let gyroscope = Vector::new(
        data.gyroscope_roll,
        -data.gyroscope_pitch,
        -data.gyroscope_yaw,
    );

    let accelerometer = Vector::new(
        data.accelerometer_z,
        data.accelerometer_x,
        -data.accelerometer_y,
    );

    ahrs.0.set_sample_period(dt);
    ahrs.0.update_no_magnetometer(gyroscope, accelerometer);
}

fn client_timeout_check(mut client: ResMut<DsuClient>) {
    const TIMEOUT_MS: u128 = 2000;
    if let Some(last) = client.last_received_instant
        && !client.receive_timeout
    {
        let duration_ms = Instant::now().duration_since(last).as_millis();
        if duration_ms > TIMEOUT_MS {
            warn!("The DSU client receive timeout ({TIMEOUT_MS} ms).");
            client.receive_timeout();
        }
    }
}

fn sync_ahrs_to_transform(mut query: Query<(&Ahrs, &mut Transform)>) {
    let (ahrs, mut transform) = query.single_mut().unwrap();

    let rot = ahrs.0.quaternion();
    // magic coordinate transformations
    let q_nwu = quat(rot.x, rot.y, rot.z, rot.w).normalize();
    // NWU -> Bevy basis rotation.
    let q_nwu_to_bevy = Quat::from_xyzw(-0.5, 0.5, 0.5, 0.5);

    transform.rotation = (q_nwu_to_bevy * q_nwu * q_nwu_to_bevy.inverse()).normalize();
}

fn gui(
    mut contexts: EguiContexts,
    mut state: ResMut<GuiState>,
    client: Option<Res<DsuClient>>,
) -> Result {
    let GuiState {
        ref mut dsu_addr_text,
        ref mut should_run_client,
        ref mut button_clicked,
    } = *state;

    egui::Window::new("Panel").show(contexts.ctx_mut()?, |ui| {
        // Address input box
        ui.add(
            TextEdit::singleline(dsu_addr_text)
                .hint_text("Address and port of the UDP server.")
                .interactive(!*should_run_client), // only interactive when the client is off
        );

        // Start/stop button
        let toggle_text = if *should_run_client {
            "Stop client"
        } else {
            "Start client"
        };
        *button_clicked = ui.toggle_value(should_run_client, toggle_text).clicked();

        // Data text
        match client {
            Some(client) if !client.ever_received() => ui.label("Waiting for first data..."),
            Some(client) if client.receive_timeout => ui.label("Receive timeout."),
            Some(client) => {
                let last_data = client.last_data.as_ref().expect("No last_data");
                ui.label(data_format(last_data))
            }
            None => ui.label("Client has not started yet"),
        };
    });

    Ok(())
}

fn gui_button_clicked(state: Res<GuiState>) -> bool {
    if state.button_clicked {
        debug!("GUI button clicked.");
    }
    state.button_clicked
}

fn data_format(data: &ControllerData) -> String {
    format!(
        "acc_x: {:6.3}, acc_y: {:6.3}, acc_z: {:6.3},
gyro_pitch: {:6.3}, gyro_yaw: {:6.3}, gyro_roll: {:6.3}",
        data.accelerometer_x,
        data.accelerometer_y,
        data.accelerometer_z,
        data.gyroscope_pitch,
        data.gyroscope_yaw,
        data.gyroscope_roll
    )
}
