use super::*;
use glam::Vec4;
use veyveytool_havok::Tracks;

#[test]
fn ids() {
    assert_eq!(
        clip_id(r"\a00_16_0015_DmgKnockBackLight_2a39c2ff.nsa")
            .unwrap()
            .0,
        160015
    );
    assert_eq!(
        clip_id("a00_00_0000_Idle_untitled_d40e5525.nsa").unwrap().0,
        0
    );
    assert_eq!(
        clip_id(r"\a65_10_1010_Attack_10_1_1_unt_723832d6.nsa")
            .unwrap()
            .0,
        65101010
    );
}

#[test]
fn tqa_is_already_unit_norm() {
    for x in [-2.5f32, -1.0, -0.3, 0.0, 0.25, 0.8, 3.0] {
        for y in [-1.7f32, 0.0, 0.4, 1.5] {
            for z in [-0.9f32, 0.0, 0.6, 2.0] {
                let v = Vec3::new(x, y, z);
                let q = tqa(v);
                let m = v.length_squared();
                let s = 2.0 / (m + 1.0);
                let q_ref =
                    Quat::from_xyzw(s * v.x, s * v.y, s * v.z, (1.0 - m) / (1.0 + m)).normalize();
                assert!((q.length() - 1.0).abs() < 1e-6);
                assert!(
                    (Vec4::from(q) - Vec4::from(q_ref)).abs().max_element() < 1e-6,
                    "v={v:?} q={q:?} q_ref={q_ref:?}"
                );
            }
        }
    }
}

#[test]
fn simd_dynamic_trans_and_rot_match_scalar() {
    let count = 21usize;
    let bone: Vec<u32> = (0..count)
        .map(|i| if i == 5 { u32::MAX } else { i as u32 })
        .collect();
    let eff_min_x: Vec<f32> = (0..count).map(|i| -1.0 + i as f32 * 0.1).collect();
    let eff_min_y: Vec<f32> = (0..count).map(|i| -0.5 + i as f32 * 0.07).collect();
    let eff_min_z: Vec<f32> = (0..count).map(|i| 0.2 - i as f32 * 0.05).collect();
    let ext_x: Vec<f32> = (0..count).map(|i| 0.001 * (i as f32 + 1.0)).collect();
    let ext_y: Vec<f32> = (0..count).map(|i| 0.0015 * (i as f32 + 1.0)).collect();
    let ext_z: Vec<f32> = (0..count).map(|i| 0.002 * (i as f32 + 1.0)).collect();
    let dt = DynTransTables {
        bone: &bone,
        eff_min_x: &eff_min_x,
        eff_min_y: &eff_min_y,
        eff_min_z: &eff_min_z,
        ext_x: &ext_x,
        ext_y: &ext_y,
        ext_z: &ext_z,
    };
    let mut t_bytes = Vec::new();
    for i in 0..count {
        let x = ((i as u32 * 97) & 0x7FF) << 21;
        let y = ((i as u32 * 131 + 17) & 0x7FF) << 10;
        let z = (i as u32 * 53 + 9) & 0x3FF;
        t_bytes.extend_from_slice(&(x | y | z).to_le_bytes());
    }

    let mut mq_x = Vec::with_capacity(count);
    let mut mq_y = Vec::with_capacity(count);
    let mut mq_z = Vec::with_capacity(count);
    let mut mq_w = Vec::with_capacity(count);
    for i in 0..count {
        let q = tqa(Vec3::new(
            -0.4 + i as f32 * 0.04,
            0.3 - i as f32 * 0.03,
            -0.2 + i as f32 * 0.02,
        ));
        mq_x.push(q.x);
        mq_y.push(q.y);
        mq_z.push(q.z);
        mq_w.push(q.w);
    }
    let dr = DynRotTables {
        bone: &bone,
        min_x: &eff_min_x,
        min_y: &eff_min_y,
        min_z: &eff_min_z,
        ext_x: &ext_x,
        ext_y: &ext_y,
        ext_z: &ext_z,
        mq_x: &mq_x,
        mq_y: &mq_y,
        mq_z: &mq_z,
        mq_w: &mq_w,
    };
    let mut r_bytes = Vec::new();
    for i in 0..count {
        let ux = (i as u16).wrapping_mul(317).wrapping_add(11);
        let uy = (i as u16).wrapping_mul(521).wrapping_add(29);
        let uz = (i as u16).wrapping_mul(733).wrapping_add(47);
        r_bytes.extend_from_slice(&ux.to_le_bytes());
        r_bytes.extend_from_slice(&uy.to_le_bytes());
        r_bytes.extend_from_slice(&uz.to_le_bytes());
    }

    let mut plain = vec![Transform::IDENTITY; count];
    apply_dyn_trans_scalar(&t_bytes, &dt, 0, &mut plain);
    apply_dyn_rot_scalar(&r_bytes, &dr, 0, &mut plain);
    let check = |kernels: &str, pose: &[Transform]| {
        for (i, (pose, plain)) in pose.iter().zip(&plain).enumerate() {
            let moved = (pose.translation - plain.translation).length();
            assert!(moved < 1e-6, "{kernels}: translation {i}");
            let turned = Vec4::from(pose.rotation) - Vec4::from(plain.rotation);
            assert!(turned.abs().max_element() < 1e-6, "{kernels}: rotation {i}");
        }
    };

    let mut pose = vec![Transform::IDENTITY; count];
    apply_dyn_trans(&t_bytes, &dt, &mut pose);
    apply_dyn_rot(&r_bytes, &dr, &mut pose);
    check("all", &pose);

    // Each width on its own; the ones the CPU lacks are skipped.
    #[cfg(target_arch = "x86_64")]
    macro_rules! check_kernels {
        ($kernels:ident, $feature:tt) => {
            if is_x86_feature_detected!($feature) {
                let mut pose = vec![Transform::IDENTITY; count];
                // SAFETY: the feature was just detected.
                let (t, r) = unsafe {
                    (
                        simd::$kernels::translations(&t_bytes, &dt, 0, &mut pose),
                        simd::$kernels::rotations(&r_bytes, &dr, 0, &mut pose),
                    )
                };
                assert!(t == r && t >= 16, "{t} translations, {r} rotations");
                apply_dyn_trans_scalar(&t_bytes, &dt, t, &mut pose);
                apply_dyn_rot_scalar(&r_bytes, &dr, r, &mut pose);
                check($feature, &pose);
            }
        };
    }
    #[cfg(target_arch = "x86_64")]
    {
        check_kernels!(sse2, "sse2");
        check_kernels!(avx2, "avx2");
        check_kernels!(avx512, "avx512f");
    }
}

#[test]
fn synthetic_nsa_decodes_static_and_dynamic() {
    let mut buf = vec![0u8; 0x300];
    let write_u16 = |b: &mut [u8], p: usize, v: u16| b[p..p + 2].copy_from_slice(&v.to_le_bytes());
    let write_u32 = |b: &mut [u8], p: usize, v: u32| b[p..p + 4].copy_from_slice(&v.to_le_bytes());
    let write_u64 = |b: &mut [u8], p: usize, v: u64| b[p..p + 8].copy_from_slice(&v.to_le_bytes());
    let write_f32 = |b: &mut [u8], p: usize, v: f32| b[p..p + 4].copy_from_slice(&v.to_le_bytes());

    // Header
    write_f32(&mut buf, 0x28, 1.0); // duration
    write_f32(&mut buf, 0x2C, 30.0); // fps
    // static_t at 0x100 (1 channel: bone 0)
    write_u64(&mut buf, 0x40, 0x100);
    write_u16(&mut buf, 0x100, 1);
    write_u16(&mut buf, 0x102, 0);
    // static_r at 0x108 (0 channels)
    write_u64(&mut buf, 0x48, 0x108);
    write_u16(&mut buf, 0x108, 0);
    // dynamic_t indirect pointer at 0x110 -> 0x118 (1 channel: bone 1)
    write_u64(&mut buf, 0x50, 0x110);
    write_u64(&mut buf, 0x110, 0x118);
    write_u16(&mut buf, 0x118, 1);
    write_u16(&mut buf, 0x11A, 1);
    // dynamic_r indirect pointer at 0x120 -> 0x128 (1 channel: bone 1)
    write_u64(&mut buf, 0x58, 0x120);
    write_u64(&mut buf, 0x120, 0x128);
    write_u16(&mut buf, 0x128, 1);
    write_u16(&mut buf, 0x12A, 1);
    // header mean factor at 0x60: min=(0,0,0), extent=(0,0,0)
    // t_count=1, r_count=1
    write_u32(&mut buf, 0x78, 1);
    write_u32(&mut buf, 0x7C, 1);
    // t_factors at 0x130: min=(1,2,3), extent=(1,1,1)
    write_u64(&mut buf, 0x80, 0x130);
    write_f32(&mut buf, 0x130, 1.0);
    write_f32(&mut buf, 0x134, 2.0);
    write_f32(&mut buf, 0x138, 3.0);
    write_f32(&mut buf, 0x13C, 1.0);
    write_f32(&mut buf, 0x140, 1.0);
    write_f32(&mut buf, 0x144, 1.0);
    // r_factors at 0x150: min=(0,0,0), extent=(0,0,0)
    write_u64(&mut buf, 0x88, 0x150);

    // Static segment at 0x170
    let s_seg = 0x170;
    write_u64(&mut buf, 0x90, s_seg as u64);
    write_u32(&mut buf, s_seg, 1); // tn
    write_u32(&mut buf, s_seg + 4, 0); // rn
    // tf: min=(10,20,30), extent=(1,1,1)
    write_f32(&mut buf, s_seg + 8, 10.0);
    write_f32(&mut buf, s_seg + 12, 20.0);
    write_f32(&mut buf, s_seg + 16, 30.0);
    write_f32(&mut buf, s_seg + 20, 1.0);
    write_f32(&mut buf, s_seg + 24, 1.0);
    write_f32(&mut buf, s_seg + 28, 1.0);
    write_u64(&mut buf, s_seg + 56, 72); // t_at
    write_u64(&mut buf, s_seg + 64, 80); // r_at
    // static_t sample: (1, 2, 3) -> Z-up (11, 22, 33) -> Y-up (11, 33, 22)
    write_u16(&mut buf, s_seg + 72, 1);
    write_u16(&mut buf, s_seg + 74, 2);
    write_u16(&mut buf, s_seg + 76, 3);

    // Dynamic segment at 0x200
    let d_seg = 0x200;
    write_u64(&mut buf, 0x08, d_seg as u64);
    write_u32(&mut buf, d_seg, 2); // 2 frames
    write_u32(&mut buf, d_seg + 4, 1); // tn=1
    write_u32(&mut buf, d_seg + 8, 1); // rn=1
    write_u64(&mut buf, d_seg + 16, 48); // t_frames
    write_u64(&mut buf, d_seg + 24, 64); // t_info
    write_u64(&mut buf, d_seg + 32, 72); // r_frames
    write_u64(&mut buf, d_seg + 40, 96); // r_info
    // Frame 0 t sample: (2, 3, 4) -> Z-up (3, 5, 7) -> Y-up (3, 7, 5)
    let f0 = (2u32 << 21) | (3u32 << 10) | 4u32;
    let f1 = (5u32 << 21) | (6u32 << 10) | 7u32;
    write_u32(&mut buf, d_seg + 48, f0);
    write_u32(&mut buf, d_seg + 52, f1);
    // r_info: mean bytes (127, 127, 127) ~ 0, factor indices (0,0,0)
    buf[d_seg + 96] = 128;
    buf[d_seg + 97] = 128;
    buf[d_seg + 98] = 128;

    let net = Network {
        skeleton: Skeleton {
            name: "test".into(),
            bones: vec![
                Bone {
                    name: "b0".into(),
                    parent: -1,
                    reference: Transform::IDENTITY,
                },
                Bone {
                    name: "b1".into(),
                    parent: 0,
                    reference: Transform::IDENTITY,
                },
            ],
        },
        channels: vec![0, 1],
    };
    let anim = animation(&buf, &net).unwrap();
    assert_eq!(anim.frame_count(), 2);
    let Tracks::Interleaved { frames, transforms } = anim.tracks else {
        panic!("expected interleaved");
    };
    assert_eq!(frames, 2);
    assert_eq!(transforms[0].translation, Vec3::new(11.0, 33.0, 22.0));
    assert_eq!(transforms[1].translation, Vec3::new(3.0, 7.0, 5.0));
    assert_eq!(transforms[2].translation, Vec3::new(11.0, 33.0, 22.0));
    assert_eq!(transforms[3].translation, Vec3::new(6.0, 10.0, 8.0));
}

/// A network with one bundle of each kind, whose offsets all lead nowhere.
#[test]
fn a_network_of_wrong_offsets_is_an_error() {
    let bundle = |kind: u32, fill: u8| {
        let mut out = vec![fill; 0x200];
        out[..4].copy_from_slice(&0x18u32.to_le_bytes());
        out[4..8].copy_from_slice(&6u32.to_le_bytes());
        out[8..12].copy_from_slice(&kind.to_le_bytes());
        out[0x20..0x28].copy_from_slice(&0x1D0u64.to_le_bytes());
        out[0x28..0x2C].copy_from_slice(&16u32.to_le_bytes());
        out
    };
    for fill in [0, 1, 0x10, 0x7F, 0x80, 0xFF] {
        assert!(network(&bundle(1, fill)).is_err());
        // The map of an animation may be missing, the rig may not.
        assert!(network(&bundle(2, fill)).is_err());
    }
    let mut endless = bundle(2, 0);
    endless[0x20..0x28].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(network(&endless).is_err());
}
