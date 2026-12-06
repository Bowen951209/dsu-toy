use std::{net::SocketAddr, str::FromStr as _};

use bevy::prelude::*;
use bevy_egui::{
    EguiContexts, EguiPrimaryContextPass,
    egui::{self, TextEdit},
};
use dsu_toy::{
    GamepadModel, MainCamera,
    dsu::{DsuServer, DsuThread},
};
use pad_motion::protocol::ControllerData;

#[derive(Resource)]
struct GuiState {
    dsu_addr_text: String,
    should_run_server: bool,
    button_clicked: bool,
}

#[derive(Component, Debug, Default, Clone, Copy)]
struct Kinematics {
    position: Vec3,
    velocity: Vec3,
    acceleration: Vec3,
    orientation: Quat,
    angvel: Vec3,
}

impl Kinematics {
    fn from_position(position: Vec3) -> Self {
        Self {
            position,
            ..Default::default()
        }
    }
}

fn main() {
    App::new()
        .add_plugins((dsu_toy::BasePlugin, TransformGizmoPlugin))
        .add_systems(Startup, insert_gui_resource)
        .add_systems(
            PostStartup,
            (insert_to_gamepad, insert_to_camera, set_gizmo_rotate),
        )
        .add_systems(
            Update,
            (
                sync_transform_to_kinematics,
                differentiate_motion,
                send_dsu.run_if(resource_exists::<DsuServer>),
            )
                .chain(),
        )
        .add_systems(Update, open_or_close_dsu_server.run_if(gui_button_clicked))
        .add_systems(EguiPrimaryContextPass, gui)
        .run();
}

fn insert_to_gamepad(
    mut commands: Commands,
    query: Query<(Entity, &Transform), With<GamepadModel>>,
) {
    debug!("Inserting kinematics and TransformGizmoFocus to the gamepad.");

    let (entity, transform) = query.single().expect("No single GamepadModel");

    commands.entity(entity).insert((
        Kinematics::from_position(transform.translation),
        TransformGizmoFocus,
    ));
}

fn insert_to_camera(mut commands: Commands, query: Query<Entity, With<MainCamera>>) {
    debug!("Inserting TransformGizmoCamera to the camera.");

    let entity = query.single().expect("No single Camera3d");
    commands.entity(entity).insert(TransformGizmoCamera);
}

/// Sets the transform gizmo mode to [TransformGizmoMode::Rotate].
///
/// We set to [TransformGizmoMode::Rotate] as the default because what we are primary doing here is
/// motion control, where [TransformGizmoMode::Translate] is not as useful.
fn set_gizmo_rotate(mut gizmo_settings: ResMut<TransformGizmoSettings>) {
    gizmo_settings.mode = TransformGizmoMode::Rotate;
}

fn sync_transform_to_kinematics(
    mut query: Query<(&mut Kinematics, &Transform), With<GamepadModel>>,
) {
    // because transform gizmo sets the transformation, sync it to kinematics position
    let (ref mut kinematics, transform) = query.single_mut().expect("No single GamepadModel");
    kinematics.position = transform.translation;
    kinematics.orientation = transform.rotation;
}

fn differentiate_motion(
    time: Res<Time>,
    mut query: Query<&mut Kinematics, With<GamepadModel>>,
    mut last: Local<Kinematics>,
) {
    let mut current = query.single_mut().expect("No single GamepadModel");

    // linear
    let dr = current.position - last.position;
    let dt = time.delta_secs();
    let v = dr / dt;
    let dv = v - last.velocity;
    let a = dv / dt;

    // rotational
    let mut dq = current.orientation * last.orientation.conjugate();
    if dq.w < 0.0 {
        dq = -dq;
    }
    let angvel = dq.normalize().to_scaled_axis() / dt;

    *last = *current;
    current.velocity = v;
    current.acceleration = a;
    current.angvel = angvel;
}

fn open_or_close_dsu_server(mut commands: Commands, mut gui_state: ResMut<GuiState>) {
    if gui_state.should_run_server {
        let Ok(addr) = SocketAddr::from_str(&gui_state.dsu_addr_text)
            .inspect_err(|err| error!("Invalid address string: {err}"))
        else {
            gui_state.should_run_server = false;
            return;
        };

        match DsuThread::start_server(addr) {
            Ok(server) => commands.insert_resource(server),
            Err(err) => error!("Failed to start DSU server: {err}"),
        }
    } else {
        commands.remove_resource::<DsuServer>();
    }
}

fn send_dsu(
    query: Query<&Kinematics, With<GamepadModel>>,
    server: Res<DsuServer>,
    time: Res<Time>,
) {
    let kinematics = query.single().expect("No single GamepadModel");

    // transform to local
    let q = kinematics.orientation.normalize();
    let gyro_body = q.inverse() * kinematics.angvel;
    // the accelerometer unit is in g
    let accel_body = q * (kinematics.acceleration - dsu_toy::GRAVITY) / dsu_toy::GRAVITY_SCALAR;

    // watch caerfully at the coordinate system here
    server.send_data(
        0,
        ControllerData {
            connected: true,
            gyroscope_roll: -gyro_body.z.to_degrees(),
            gyroscope_pitch: gyro_body.x.to_degrees(),
            gyroscope_yaw: -gyro_body.y.to_degrees(),
            accelerometer_x: accel_body.x,
            accelerometer_y: -accel_body.y,
            accelerometer_z: accel_body.z,
            motion_data_timestamp: time.elapsed().as_micros() as u64,
            ..Default::default()
        },
    );
}

fn gui(
    mut contexts: EguiContexts,
    mut gizmo_settings: ResMut<TransformGizmoSettings>,
    mut state: ResMut<GuiState>,
) -> Result {
    let GuiState {
        ref mut dsu_addr_text,
        ref mut should_run_server,
        ref mut button_clicked,
    } = *state;

    egui::Window::new("Panel").show(contexts.ctx_mut()?, |ui| {
        ui.add(
            TextEdit::singleline(dsu_addr_text)
                .hint_text("Address and port of the UDP server.")
                .interactive(!*should_run_server), // only interactive when the server is off
        );

        let toggle_text = if *should_run_server {
            "Stop server"
        } else {
            "Start server"
        };
        *button_clicked = ui.toggle_value(should_run_server, toggle_text).clicked();

        ui.radio_value(
            &mut gizmo_settings.mode,
            TransformGizmoMode::Rotate,
            "Rotate",
        );
        ui.radio_value(
            &mut gizmo_settings.mode,
            TransformGizmoMode::Translate,
            "Translate",
        );
    });

    Ok(())
}

fn gui_button_clicked(state: Res<GuiState>) -> bool {
    if state.button_clicked {
        debug!("GUI button clicked.");
    }
    state.button_clicked
}

fn insert_gui_resource(mut commands: Commands) {
    commands.insert_resource(GuiState {
        dsu_addr_text: "127.0.0.1:26760".to_string(),
        should_run_server: false,
        button_clicked: false,
    });
}
