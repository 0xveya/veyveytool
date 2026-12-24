use super::animation;
use crate::Network;
use glam::{Quat, Vec3};
use veyveytool_havok::{Bone, Skeleton, Tracks, Transform};

const HEADER: usize = 0xC0;

/// A clip under construction: a header of offsets and the sections after it.
struct Nsa(Vec<u8>);

impl Nsa {
    /// No channels, no factors and no sections: just a length and a rate.
    fn new() -> Self {
        let mut clip = Self(vec![0; HEADER]);
        clip.set(0x28, &2.0f32.to_le_bytes());
        clip.set(0x2C, &30.0f32.to_le_bytes());
        for list in [0x40, 0x48] {
            clip.section(list, &[0, 0]);
        }
        clip.moving(0x50, &[]);
        clip.moving(0x58, &[]);
        clip
    }

    fn set(&mut self, at: usize, bytes: &[u8]) {
        self.0[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn section(&mut self, pointer: usize, bytes: &[u8]) -> usize {
        self.0.resize(self.0.len().next_multiple_of(8), 0);
        let at = self.0.len();
        self.0.extend_from_slice(bytes);
        self.set(pointer, &(at as u64).to_le_bytes());
        at
    }

    fn still(&mut self, pointer: usize, channels: &[u16]) {
        self.section(pointer, &channel_list(channels));
    }

    fn moving(&mut self, pointer: usize, channels: &[u16]) {
        let list = self.section(pointer, &[0; 8]);
        self.section(list, &channel_list(channels));
    }

    /// Set the factor list whose count is at `count`.
    fn factors(&mut self, count: usize, pointer: usize, factors: &[[f32; 6]]) {
        self.set(count, &(factors.len() as u32).to_le_bytes());
        self.section(pointer, &floats(&factors.concat()));
    }
}

fn channel_list(channels: &[u16]) -> Vec<u8> {
    let mut out = (channels.len() as u16).to_le_bytes().to_vec();
    out.extend(channels.iter().flat_map(|c| c.to_le_bytes()));
    out
}

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn shorts(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn network(bones: usize, channels: &[u16]) -> Network {
    let bones = (0..bones)
        .map(|i| Bone {
            name: format!("b{i}"),
            parent: i as i32 - 1,
            reference: Transform {
                translation: Vec3::splat(i as f32),
                ..Transform::IDENTITY
            },
        })
        .collect();
    Network {
        skeleton: Skeleton {
            name: String::new(),
            bones,
        },
        channels: channels.to_vec(),
    }
}

fn poses(data: &[u8], net: &Network) -> (usize, Vec<Transform>) {
    match animation(data, net).unwrap().tracks {
        Tracks::Interleaved { frames, transforms } => (frames, transforms),
        _ => panic!("expected interleaved tracks"),
    }
}

/// Animated translations of `channels`, one unit per step on every axis,
/// for as many frames as `rows` holds.
fn moving_clip(channels: &[u16], frames: u32, info: &[u8], rows: &[[u32; 3]]) -> Vec<u8> {
    let mut clip = Nsa::new();
    clip.moving(0x50, channels);
    clip.factors(
        0x78,
        0x80,
        &[
            [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            [10.0, 20.0, 30.0, 2.0, 2.0, 2.0],
        ],
    );
    // Means are worth one unit per step too, from 0.
    clip.set(0x60, &floats(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
    let segment = clip.section(0x08, &[0; 48]);
    clip.set(segment, &frames.to_le_bytes());
    clip.set(segment + 4, &(channels.len() as u32).to_le_bytes());
    let info_at = clip.0.len();
    clip.0.extend_from_slice(info);
    let rows_at = clip.0.len();
    for [x, y, z] in rows {
        let sample = x << 21 | y << 10 | z;
        clip.0.extend_from_slice(&sample.to_le_bytes());
    }
    for (field, at) in [(16, rows_at), (24, info_at)] {
        clip.set(segment + field, &((at - segment) as u64).to_le_bytes());
    }
    clip.0
}

#[test]
fn a_clip_without_channels_holds_the_bind_pose() {
    let net = network(2, &[0, 1]);
    let animation = animation(&Nsa::new().0, &net).unwrap();
    assert_eq!(animation.duration, 2.0);
    assert_eq!(animation.frame_duration, 1.0 / 30.0);
    assert!(animation.root_motion.is_none());
    let (frames, pose) = poses(&Nsa::new().0, &net);
    assert_eq!(frames, 1);
    assert_eq!(pose[1].translation, Vec3::ONE);
}

#[test]
fn still_channels_set_their_bone_and_skip_unknown_ones() {
    let mut clip = Nsa::new();
    // Channel 0 is bone 2, 1 names a bone the rig lacks, 9 is not mapped.
    clip.still(0x40, &[9, 1, 0]);
    clip.still(0x48, &[0]);
    let mut segment = Vec::new();
    segment.extend([3u32, 1].iter().flat_map(|v| v.to_le_bytes()));
    segment.extend(floats(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
    segment.extend(floats(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
    segment.extend([72u64, 90].iter().flat_map(|v| v.to_le_bytes()));
    segment.extend(shorts(&[7, 7, 7, 8, 8, 8, 1, 2, 3]));
    // A quarter-angle tangent of 1 on X is a half turn around it.
    segment.extend(shorts(&[1, 0, 0]));
    clip.section(0x90, &segment);
    let (_, pose) = poses(&clip.0, &network(3, &[2, 40]));
    assert_eq!(pose[0].translation, Vec3::ZERO);
    assert_eq!(pose[1].translation, Vec3::ONE);
    assert_eq!(pose[2].translation, Vec3::new(1.0, 3.0, 2.0));
    assert_eq!(pose[2].rotation, Quat::from_xyzw(-1.0, 0.0, 0.0, 0.0));
}

#[test]
fn moving_channels_add_their_mean_and_pick_a_factor_per_axis() {
    // X from the second factor set, Y from the first, Z from one that does
    // not exist and so counts single units from zero.
    let info = [1, 2, 3, 1, 0, 9];
    let clip = moving_clip(&[0], 2, &info, &[[5, 6, 7], [0, 0, 0]]);
    let (frames, pose) = poses(&clip, &network(1, &[0]));
    assert_eq!(frames, 2);
    // Z-up (10 + 1 + 5 * 2, 2 + 6, 3 + 7), with Y and Z swapped.
    assert_eq!(pose[0].translation, Vec3::new(21.0, 10.0, 8.0));
    assert_eq!(pose[1].translation, Vec3::new(11.0, 3.0, 2.0));
}

#[test]
fn a_cut_off_last_frame_only_fails_when_a_bone_needs_it() {
    let rows = [[1, 0, 0], [2, 0, 0], [3, 0, 0], [4, 0, 0]];
    let mut clip = moving_clip(&[0, 1], 2, &[0; 12], &rows);
    clip.truncate(clip.len() - 4);
    let (frames, pose) = poses(&clip, &network(1, &[0]));
    assert_eq!(frames, 2);
    assert_eq!(pose[1].translation, Vec3::new(3.0, 0.0, 0.0));
    let error = animation(&clip, &network(2, &[0, 1])).unwrap_err();
    assert_eq!(error.to_string(), "truncated");
}

#[test]
fn a_network_without_a_channel_map_uses_channels_as_bones() {
    let clip = moving_clip(&[1, 5], 1, &[0; 12], &[[4, 0, 0], [9, 9, 9]]);
    let (_, pose) = poses(&clip, &network(2, &[]));
    assert_eq!(pose[0].translation, Vec3::ZERO);
    assert_eq!(pose[1].translation, Vec3::new(4.0, 0.0, 0.0));
}

#[test]
fn root_motion_is_turned_y_up() {
    let clip = |samples: u32| {
        let mut clip = Nsa::new();
        let mut segment = vec![0; 0x68];
        segment[0x24..0x28].copy_from_slice(&samples.to_le_bytes());
        segment[0x28..0x40].copy_from_slice(&floats(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
        segment[0x58..0x60].copy_from_slice(&0x68u64.to_le_bytes());
        segment[0x60..0x68].copy_from_slice(&0x70u64.to_le_bytes());
        for sample in [1u32 << 21 | 2 << 10 | 3, 4 << 21] {
            segment.extend(sample.to_le_bytes());
        }
        // No turn, then half a turn around the vertical axis.
        segment.extend(shorts(&[0, 0, 0, 0, 0, 1]));
        clip.section(0xB8, &segment);
        animation(&clip.0, &network(1, &[0])).map(|a| a.root_motion)
    };
    let motion = clip(2).unwrap().expect("root motion");
    assert_eq!(motion.duration, 2.0);
    assert_eq!(motion.samples[0].truncate(), Vec3::new(1.0, 3.0, 2.0));
    assert_eq!(motion.samples[0].w, 0.0);
    assert_eq!(motion.samples[1].x, 4.0);
    assert!((motion.samples[1].w.abs() - std::f32::consts::PI).abs() < 1e-4);
    assert!(clip(0).unwrap().is_none());
    assert_eq!(clip(4).unwrap_err().to_string(), "truncated");
}

#[test]
fn a_truncated_header_is_an_error() {
    let clip = Nsa::new().0;
    let net = network(1, &[0]);
    for len in [0, 0x2A, 0x90, HEADER, clip.len() - 1] {
        assert!(animation(&clip[..len], &net).is_err(), "{len} bytes");
    }
}

#[test]
fn wrong_counts_and_offsets_are_errors() {
    let net = network(2, &[0, 1]);
    let clip = moving_clip(&[0, 1], 2, &[0; 12], &[[0; 3]; 4]);
    assert!(animation(&clip, &net).is_ok());
    let segment = u64::from_le_bytes(clip[8..16].try_into().unwrap()) as usize;
    let fields = [
        0x08,
        0x40,
        0x50,
        0x78,
        0x80,
        segment,
        segment + 4,
        segment + 16,
    ];
    for at in fields {
        for wrong in [i32::MAX as u64, u64::MAX - 1, i64::MAX as u64] {
            let mut clip = clip.clone();
            // Not the count or offset after a count of four bytes.
            let bytes = if [0x78, segment, segment + 4].contains(&at) {
                &(wrong as u32 & i32::MAX as u32).to_le_bytes()[..]
            } else {
                &wrong.to_le_bytes()
            };
            clip[at..at + bytes.len()].copy_from_slice(bytes);
            let result = animation(&clip, &net);
            // More channels than the list has are left out.
            assert!(result.is_err() || at == segment + 4, "{at:#x} = {wrong:#x}");
        }
    }
}

#[test]
fn a_small_clip_never_unfolds_into_a_huge_one() {
    let rows = [[0; 3]; 10_000];
    let clip = moving_clip(&[0], 10_000, &[0; 6], &rows);
    assert!(animation(&clip, &network(100, &[0])).is_ok());
    assert!(animation(&clip, &network(1000, &[0])).is_err());
}
