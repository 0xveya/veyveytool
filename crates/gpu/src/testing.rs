//! Hand-built scenes, and the device tests share or skip without.
use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, MutexGuard};
use veyveytool_viewport::glam::{Mat4, Vec3};
use veyveytool_viewport::{Camera, Flver, Mesh, Overlay, Rig, Scene, Texture};

/// A 2 m square facing the enemy's front, `z` meters behind the origin.
pub fn quad(material: &str, z: f32) -> Mesh {
    let mut mesh = Mesh {
        material: material.into(),
        triangles: vec![[0, 1, 2], [2, 1, 3]],
        ..Mesh::default()
    };
    mesh.vertices.resize_with(4, Default::default);
    let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
    for (v, (u, t)) in mesh.vertices.iter_mut().zip(corners) {
        v.position = Vec3::new(u * 2.0 - 1.0, t * 2.0, z);
        v.uv = [u, t];
    }
    mesh
}

/// A rig without bones: its meshes only follow the root.
pub fn rig(meshes: Vec<Mesh>) -> Rig {
    let flver = Flver {
        version: 0x20010,
        bones: Vec::new(),
        dummies: Vec::new(),
        meshes,
        bounds: (Vec3::splat(-1.0), Vec3::splat(2.0)),
    };
    Rig::new(flver, None)
}

pub fn overlay() -> Overlay {
    Overlay {
        rings: Vec::new(),
        player: None,
        zones: Vec::new(),
        grid: false,
        front_cone: false,
        effects: false,
        textures: true,
        ..Overlay::default()
    }
}

pub fn pose<'a>(rig: &'a Rig, overlay: &'a Overlay, camera: &'a Camera) -> Scene<'a> {
    Scene {
        rig,
        bones: &[],
        root: Mat4::IDENTITY,
        camera,
        overlay,
    }
}

/// Opaque green, or red where `x + y` is odd.
pub fn texture(width: u32, height: u32) -> Texture {
    let texel = |x, y| {
        if (x + y) % 2 == 0 {
            [0, 255, 0, 255]
        } else {
            [255, 0, 0, 255]
        }
    };
    Texture {
        name: "checker".into(),
        width,
        height,
        rgba: (0..height)
            .flat_map(|y| (0..width).flat_map(move |x| texel(x, y)))
            .collect(),
    }
}

/// A test's device, and its turn to use one: drivers can deadlock when many
/// are opened and closed at once.
pub struct Turn<T> {
    // Closed before the turn ends.
    device: T,
    _turn: MutexGuard<'static, ()>,
}

impl<T> Deref for Turn<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.device
    }
}

impl<T> DerefMut for Turn<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.device
    }
}

/// What `open` returns, or `None` with a note in the test's output on a machine
/// without a GPU. `VEYVEYTOOL_TEST_GPU=required` fails there too.
///
/// # Panics
/// When there is a GPU and opening it fails.
pub fn or_skip<T>(open: impl FnOnce() -> anyhow::Result<T>) -> Option<Turn<T>> {
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let required = std::env::var_os("VEYVEYTOOL_TEST_GPU").is_some_and(|v| v == "required");
    let device = match open() {
        Ok(device) => device,
        Err(error) if error.is::<crate::NoAdapter>() && !required => {
            eprintln!("SKIPPED: {error:#}");
            return None;
        }
        Err(error) => panic!("{error:#}"),
    };
    Some(Turn {
        device,
        _turn: turn,
    })
}
