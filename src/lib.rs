// TODO: buttons & triggers

pub mod dsu;

#[cfg(feature = "debug_camera")]
use bevy::camera_controller::free_camera::{FreeCamera, FreeCameraPlugin};

use bevy::color::palettes::css::GRAY;
use bevy::dev_tools::infinite_grid::{InfiniteGrid, InfiniteGridPlugin, InfiniteGridSettings};
use bevy::prelude::*;
use bevy_egui::prelude::*;

pub const GRAVITY_SCALAR: f32 = 9.80665;
pub const GRAVITY: Vec3 = vec3(0.0, -GRAVITY_SCALAR, 0.0);

pub struct BasePlugin;

impl Plugin for BasePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((DefaultPlugins, InfiniteGridPlugin, EguiPlugin::default()));
        #[cfg(feature = "debug_camera")]
        app.add_plugins(FreeCameraPlugin);
        app.add_systems(Startup, (setup_scene, configure_egui));
    }
}

#[derive(Component)]
pub struct GamepadModel;

#[derive(Component)]
pub struct MainCamera;

fn setup_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // gamepad model
    let cuboid = meshes.add(Cuboid::from_size(vec3(1.0, 0.05, 0.5)));
    let material = materials.add(StandardMaterial::from_color(GRAY));
    let position = Vec3::ZERO;
    commands.spawn((
        GamepadModel,
        Mesh3d(cuboid),
        MeshMaterial3d(material),
        Transform::from_translation(position),
    ));

    // light
    commands.spawn((
        DirectionalLight::default(),
        Transform::default().looking_to(vec3(1.0, -1.0, -1.0), Dir3::Y),
    ));

    // infinite grid
    commands.spawn((InfiniteGrid, InfiniteGridSettings::default()));

    // camera
    commands.spawn((
        MainCamera,
        Camera3d::default(),
        Transform::from_xyz(1.0, 1.0, 1.0).looking_at(Vec3::ZERO, Dir3::Y),
        #[cfg(feature = "debug_camera")]
        FreeCamera::default(),
    ));
}

fn configure_egui(mut commands: Commands) {
    commands.insert_resource(EguiGlobalSettings {
        enable_absorb_bevy_input_system: true,
        ..Default::default()
    });
}
