use super::*;
use std::fs;
use std::sync::Arc;
use veyveytool_formats::bnd::{
    self, Binder, BinderEntryFull, BinderKind, BinderMeta, write_full, write_split_full,
};
use veyveytool_formats::dcx;
use veyveytool_formats::fmg::{Fmg, FmgEntry};
use veyveytool_params::paramdef::{ParamDef, ParamDefSet};
use veyveytool_params::table::{ParamMeta, ParamRow, ParamTable};
use veyveytool_textures::{Tpf, TpfTexture, rgba_to_dds, write_tpf};

fn sample_dds() -> Vec<u8> {
    let rgba = vec![
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
    ];
    rgba_to_dds(2, 2, &rgba).unwrap()
}

fn sample_tpf() -> Vec<u8> {
    write_tpf(&Tpf {
        platform: 0,
        flag2: 3,
        encoding: 1,
        textures: vec![TpfTexture {
            name: "hero_a".into(),
            format: 10,
            tex_type: 0,
            mipmaps: 1,
            flags1: 0,
            float_struct: None,
            data: sample_dds(),
        }],
    })
    .unwrap()
}

fn sample_fmg() -> Vec<u8> {
    Fmg {
        version: 2,
        big_endian: false,
        entries: vec![
            FmgEntry {
                id: 1000,
                text: Some("Longsword".into()),
            },
            FmgEntry {
                id: 1001,
                text: None,
            },
            FmgEntry {
                id: 1002,
                text: Some("Claymore".into()),
            },
        ],
    }
    .write()
}

#[test]
fn classifies_paths_and_detects_capabilities() {
    assert_eq!(classify_path("/chr/c1000.chrbnd.dcx"), FileKind::Models);
    assert_eq!(classify_path("/chr/c1000.anibnd.dcx"), FileKind::Animations);
    assert_eq!(
        classify_path("/script/aicommon.luabnd.dcx"),
        FileKind::Scripts
    );
    assert_eq!(classify_path("/msg/engus/item.msgbnd.dcx"), FileKind::Text);
    assert_eq!(
        classify_path("/param/GameParam/GameParam.parambnd.dcx"),
        FileKind::Params
    );
    assert_eq!(
        classify_path("/parts/bd_m_1000.tpf.dcx"),
        FileKind::Textures
    );
    assert_eq!(
        classify_path("/map/mapstudio/m10_00_00_00.msb"),
        FileKind::Maps
    );

    let tpf_dcx = dcx::compress_dflt(&sample_tpf());
    let caps = inspect_capabilities("foo.tpf.dcx", &tpf_dcx);
    assert!(caps.dcx && caps.tpf && !caps.binder);
}

#[test]
fn browses_nested_binder_and_previews_texture_without_unpacking() {
    let tpf = sample_tpf();
    let binder = write_full(&Binder {
        meta: BinderMeta {
            kind: BinderKind::Bnd4,
            version: "07D7R6".into(),
            raw_format: 0x74,
            big_endian: false,
            bit_big_endian: false,
            unicode: true,
            flag1: false,
            flag2: false,
            extended: 4,
            unk0f: 0,
            unk18: 0,
        },
        entries: vec![BinderEntryFull {
            id: 100,
            name: r"N:\GR\chr\c1000\c1000.tpf".into(),
            flags: 0x02,
            data: tpf,
            uncompressed_size: None,
        }],
    })
    .unwrap();
    let packed = dcx::compress_dflt(&binder);

    let top = list_container("c1000.chrbnd.dcx", &packed, None).unwrap();
    assert_eq!(top.len(), 1);
    assert_eq!(top[0].display, "c1000.tpf");
    assert!(top[0].expandable);

    let (tpf_name, tpf_bytes) = read_entry_chain("c1000.chrbnd.dcx", &packed, None, &[0]).unwrap();
    let inner = list_container(&tpf_name, &tpf_bytes, None).unwrap();
    assert_eq!(inner.len(), 1);
    assert_eq!(inner[0].display, "hero_a.dds");
    assert!(inner[0].is_texture);

    let (dds_name, dds_bytes) =
        read_entry_chain("c1000.chrbnd.dcx", &packed, None, &[0, 0]).unwrap();
    let preview = preview_dds(&dds_name, &dds_bytes, 64).unwrap();
    assert_eq!((preview.width, preview.height), (2, 2));
    assert_eq!(preview.info.format, "RGBA8");
}

#[test]
fn opens_and_repacks_nested_binder_fmg_param_tpf_byte_identically() {
    let dir = tempfile::tempdir().unwrap();
    let xml = r#"<PARAMDEF><ParamType>MINI_ST</ParamType><DataVersion>1</DataVersion><Fields>
        <Field Def="s32 val = 0" />
    </Fields></PARAMDEF>"#;
    let mut defs = ParamDefSet::default();
    defs.insert(ParamDef::parse_xml(xml).unwrap());
    let defs = Arc::new(defs);

    let param_bytes = ParamTable {
        meta: ParamMeta {
            param_type: "MINI_ST".into(),
            param_type_pad: 0,
            unk06: 0,
            paramdef_data_version: 1,
            big_endian: false,
            format2d: 0,
            format2e: 0,
            paramdef_format_version: 1,
            row_size: 4,
        },
        rows: vec![ParamRow {
            id: 1,
            name: Some("Alpha".into()),
            data: 42i32.to_le_bytes().to_vec(),
        }],
    }
    .write()
    .unwrap();

    let fmg_bytes = sample_fmg();
    let tpf_bytes = sample_tpf();
    let orig_binder = write_full(&Binder {
        meta: BinderMeta {
            kind: BinderKind::Bnd4,
            version: "07D7R6".into(),
            raw_format: 0x74,
            big_endian: false,
            bit_big_endian: false,
            unicode: true,
            flag1: false,
            flag2: false,
            extended: 4,
            unk0f: 0,
            unk18: 0,
        },
        entries: vec![
            BinderEntryFull {
                id: 100,
                name: r"N:\data\item.fmg".into(),
                flags: 0x02,
                data: fmg_bytes.clone(),
                uncompressed_size: Some(fmg_bytes.len() as u64),
            },
            BinderEntryFull {
                id: 200,
                name: r"N:\data\mini.param".into(),
                flags: 0x02,
                data: param_bytes.clone(),
                uncompressed_size: Some(param_bytes.len() as u64),
            },
            BinderEntryFull {
                id: 300,
                name: r"N:\data\tex.tpf".into(),
                flags: 0x02,
                data: tpf_bytes.clone(),
                uncompressed_size: Some(tpf_bytes.len() as u64),
            },
        ],
    })
    .unwrap();

    let src = dir.path().join("bundle.bnd.dcx");
    fs::write(&src, dcx::compress_dflt(&orig_binder)).unwrap();

    let open_opts = OpenOptions {
        textures: TextureFormat::Dds,
        text: TextFormat::Json,
        params: ParamFormat::Toml,
        recursive: true,
        paramdefs: Some(defs.clone()),
        ..Default::default()
    };
    let out = dir.path().join("out");
    let rep = open_file(&src, &out, &open_opts).unwrap();
    assert!(rep.errors.is_empty(), "{:?}", rep.errors);

    let unpacked = out.join("bundle-bnd-dcx");
    assert!(unpacked.join("data/item.fmg.json").is_file());
    assert!(unpacked.join("data/mini.param.toml").is_file());
    assert!(unpacked.join("data/tex-tpf/hero_a.dds").is_file());

    // Repack without edits -> uncompressed binder MUST be 100% byte-identical!
    let repack_dir = dir.path().join("repacked");
    let pack_opts = PackOptions {
        output: Some(repack_dir.clone()),
        paramdefs: Some(defs.clone()),
        ..Default::default()
    };
    let pack_rep = pack_path(&unpacked, &pack_opts).unwrap();
    assert_eq!(pack_rep.packed, 1);
    let repacked_raw =
        dcx::decompress(&fs::read(repack_dir.join("bundle.bnd.dcx")).unwrap()).unwrap();
    assert_eq!(repacked_raw, orig_binder);

    // Edit FMG text and PARAM value, repack again -> edits reflected and `.bak` created once!
    let fmg_path = unpacked.join("data/item.fmg.json");
    let fmg_text = fs::read_to_string(&fmg_path)
        .unwrap()
        .replace("Longsword", "Broadsword");
    fs::write(&fmg_path, fmg_text).unwrap();

    let param_path = unpacked.join("data/mini.param.toml");
    let param_text = fs::read_to_string(&param_path)
        .unwrap()
        .replace("val = 42", "val = 99");
    fs::write(&param_path, param_text).unwrap();

    pack_path(&unpacked, &pack_opts).unwrap();
    let bak = repack_dir.join("bundle.bnd.dcx.bak");
    assert!(bak.is_file(), "backup created on overwrite");
    let bak_bytes = fs::read(&bak).unwrap();
    let edited_bnd = bnd::read_full(&fs::read(repack_dir.join("bundle.bnd.dcx")).unwrap()).unwrap();
    let edited_fmg = Fmg::parse(&edited_bnd.entries[0].data).unwrap();
    assert_eq!(edited_fmg.entries[0].text.as_deref(), Some("Broadsword"));
    let edited_param = ParamTable::parse(&edited_bnd.entries[1].data).unwrap();
    assert_eq!(
        i32::from_le_bytes(edited_param.rows[0].data.clone().try_into().unwrap()),
        99
    );

    // Third repack must NOT overwrite `.bak`.
    pack_path(&unpacked, &pack_opts).unwrap();
    assert_eq!(fs::read(&bak).unwrap(), bak_bytes);
}

#[test]
fn opens_tpf_to_png_and_repacks_edited_png() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("icons.tpf");
    fs::write(&src, sample_tpf()).unwrap();

    let out = dir.path().join("out");
    let rep = open_file(
        &src,
        &out,
        &OpenOptions {
            textures: TextureFormat::Png,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(rep.errors.is_empty());
    let unpacked = out.join("icons-tpf");
    assert!(unpacked.join("hero_a.png").is_file());

    let packed_dir = dir.path().join("packed");
    pack_path(
        &unpacked,
        &PackOptions {
            output: Some(packed_dir.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    let tpf = veyveytool_textures::read_tpf_full(&fs::read(packed_dir.join("icons.tpf")).unwrap())
        .unwrap();
    assert_eq!(tpf.textures.len(), 1);
    let decoded =
        veyveytool_textures::decode_dds("hero_a", &tpf.textures[0].data, u32::MAX).unwrap();
    assert_eq!((decoded.width, decoded.height), (2, 2));
    assert_eq!(&decoded.rgba[0..4], &[255, 0, 0, 255]);
}

#[test]
fn repacks_yabber_and_witchybnd_xml_manifests() {
    let dir = tempfile::tempdir().unwrap();
    let yabber_dir = dir.path().join("sample-bnd4-dcx");
    fs::create_dir_all(yabber_dir.join("GR/script")).unwrap();
    fs::write(yabber_dir.join("GR/script/a.lua"), b"-- hello\n").unwrap();
    fs::write(
        yabber_dir.join("_yabber-bnd4.xml"),
        r#"<?xml version="1.0" encoding="utf-8"?>
<bnd4>
  <filename>sample.luabnd.dcx</filename>
  <compression>DCX_DFLT_10000_44_9</compression>
  <timestamp>07D7R6</timestamp>
  <format>0x74</format>
  <bigendian>False</bigendian>
  <flag1>False</flag1>
  <flag2>False</flag2>
  <unicode>True</unicode>
  <extended>0x04</extended>
  <files>
    <file>
      <flags>0x40</flags>
      <id>1000</id>
      <root>N:\</root>
      <path>GR\script\a.lua</path>
    </file>
  </files>
</bnd4>"#,
    )
    .unwrap();

    assert!(is_packable_path(&yabber_dir));
    let out = dir.path().join("out");
    let rep = pack_path(
        &yabber_dir,
        &PackOptions {
            output: Some(out.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rep.packed, 1);
    let bnd = bnd::read_full(&fs::read(out.join("sample.luabnd.dcx")).unwrap()).unwrap();
    assert_eq!(bnd.entries.len(), 1);
    assert_eq!(bnd.entries[0].id, 1000);
    assert_eq!(bnd.entries[0].name, r"N:\GR\script\a.lua");
    assert_eq!(bnd.entries[0].data, b"-- hello\n");

    // WitchyBND TPF manifest
    let witchy_dir = dir.path().join("map-tpf-dcx");
    fs::create_dir_all(&witchy_dir).unwrap();
    fs::write(witchy_dir.join("world.dds"), sample_dds()).unwrap();
    fs::write(
        witchy_dir.join("_witchy-tpf.xml"),
        r#"<?xml version="1.0" encoding="utf-8"?>
<tpf>
  <filename>world.tpf.dcx</filename>
  <compression>DCX_KRAK</compression>
  <compressionLevel>6</compressionLevel>
  <encoding>0x01</encoding>
  <flag2>0x03</flag2>
  <platform>PC</platform>
  <textures>
    <texture>
      <name>world.dds</name>
      <format>10</format>
      <flags1>0x00</flags1>
    </texture>
  </textures>
</tpf>"#,
    )
    .unwrap();

    let rep2 = pack_path(
        &witchy_dir,
        &PackOptions {
            output: Some(out.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rep2.packed, 1);
    assert_eq!(rep2.fallbacks.len(), 1, "KRAK should note DFLT fallback");
    let tpf =
        veyveytool_textures::read_tpf_full(&fs::read(out.join("world.tpf.dcx")).unwrap()).unwrap();
    assert_eq!(tpf.textures[0].name, "world");
}

#[test]
fn opens_and_repacks_split_bxf3_and_refuses_game_dir_write() {
    let dir = tempfile::tempdir().unwrap();
    let bxf = Binder {
        meta: BinderMeta {
            kind: BinderKind::Bxf3,
            version: "07D7R6".into(),
            raw_format: 0x74,
            big_endian: false,
            bit_big_endian: false,
            unicode: false,
            flag1: false,
            flag2: false,
            extended: 0,
            unk0f: 0,
            unk18: 0,
        },
        entries: vec![BinderEntryFull {
            id: 0,
            name: "tex0.tpf.dcx".into(),
            flags: 0x02,
            data: dcx::compress_dflt(&sample_tpf()),
            uncompressed_size: None,
        }],
    };
    let (hdr, body) = write_split_full(&bxf).unwrap();
    let src_dir = dir.path().join("src");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(src_dir.join("map.tpfbhd"), &hdr).unwrap();
    fs::write(src_dir.join("map.tpfbdt"), &body).unwrap();

    let out = dir.path().join("out");
    open_file(
        &src_dir.join("map.tpfbhd"),
        &out,
        &OpenOptions {
            recursive: false,
            ..Default::default()
        },
    )
    .unwrap();

    // Refuse writing into a game dir by default.
    let fake_game = dir.path().join("game");
    fs::create_dir_all(&fake_game).unwrap();
    fs::write(fake_game.join("DarkSoulsRemastered.exe"), b"").unwrap();
    assert!(is_inside_game_dir(&fake_game.join("map.tpfbhd")));
    assert!(
        pack_path(
            &out.join("map-tpfbhd"),
            &PackOptions {
                output: Some(fake_game.clone()),
                allow_game_dir: false,
                ..Default::default()
            }
        )
        .is_err()
    );

    // Writing to a normal folder succeeds byte-identically.
    let packed = dir.path().join("packed");
    pack_path(
        &out.join("map-tpfbhd"),
        &PackOptions {
            output: Some(packed.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(fs::read(packed.join("map.tpfbhd")).unwrap(), hdr);
    assert_eq!(fs::read(packed.join("map.tpfbdt")).unwrap(), body);
}
