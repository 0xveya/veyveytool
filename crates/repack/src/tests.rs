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
use veyveytool_textures::{Tpf, TpfTexture, encode_for_tpf, write_tpf};

fn sample_dds() -> Vec<u8> {
    let rgba = [[255, 0, 0, 255], [0, 0, 255, 0]].repeat(2);
    encode_for_tpf(2, 5, 2, 2, rgba.as_flattened()).unwrap().0
}

fn sample_tpf() -> Vec<u8> {
    write_tpf(&Tpf {
        platform: 0,
        flag2: 3,
        encoding: 1,
        pre_data_pad: 0,
        textures: vec![TpfTexture {
            name: "hero_a".into(),
            format: 23,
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
        trailing_zeros: 0,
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
            data_alignment: 16,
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
    assert_eq!(preview.info.format, "BC3 (DXT5)");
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
            strings_offset_is_eof: false,
            strings_offset_align: 0,
            pre_data_pad: 0,
            dedup_names: false,
            trailing_hex: String::new(),
            strings_offset_override: None,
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
            data_alignment: 16,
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
    assert_eq!(
        fs::read(packed_dir.join("icons.tpf")).unwrap(),
        sample_tpf(),
        "nothing was edited"
    );

    let green = [0u8, 255, 0, 255].repeat(8);
    fs::write(
        unpacked.join("hero_a.png"),
        open::encode_png(4, 2, &green).unwrap(),
    )
    .unwrap();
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
    let edited = &tpf.textures[0];
    assert_eq!(edited.mipmaps, 3, "4x2, 2x1 and 1x1");
    assert_eq!(edited.format, 23);
    assert_eq!(&edited.data[84..88], b"DXT5");
    assert_eq!(edited.data.len(), 128 + 3 * 16);
    let decoded = veyveytool_textures::decode_dds("hero_a", &edited.data, u32::MAX).unwrap();
    assert_eq!(decoded.rgba, green);
}

fn binder_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    write_full(&Binder {
        meta: BinderMeta {
            kind: BinderKind::Bnd3,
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
            data_alignment: 16,
        },
        entries: files
            .iter()
            .enumerate()
            .map(|(i, (name, data))| BinderEntryFull {
                id: i as i32,
                name: (*name).into(),
                flags: 0x40,
                data: data.to_vec(),
                uncompressed_size: Some(data.len() as u64),
            })
            .collect(),
    })
    .unwrap()
}

#[test]
fn a_file_that_cant_be_converted_stays_in_the_binder() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("a.luabnd");
    let dds = sample_dds();
    let bytes = binder_of(&[
        ("broken.lua", b"\x1bLua\x50 no script"),
        ("broken.esd", b"fSSL no state machine"),
        ("broken.dds", b"DDS no picture"),
        ("good.dds", &dds),
    ]);
    fs::write(&src, &bytes).unwrap();
    let out = dir.path().join("out");
    let options = OpenOptions {
        textures: TextureFormat::Png,
        scripts: ScriptFormat::Lua,
        ..Default::default()
    };
    let report = open_file(&src, &out, &options).unwrap();
    assert_eq!(report.errors.len(), 3, "{:?}", report.errors);
    let packed = dir.path().join("packed");
    let pack = PackOptions {
        output: Some(packed.clone()),
        ..Default::default()
    };
    pack_path(&out.join("a-luabnd"), &pack).unwrap();
    assert_eq!(fs::read(packed.join("a.luabnd")).unwrap(), bytes);

    let png = open::encode_png(3, 5, &[0, 255, 0, 255].repeat(15)).unwrap();
    fs::write(out.join("a-luabnd/good.png"), png).unwrap();
    pack_path(&out.join("a-luabnd"), &pack).unwrap();
    let edited = bnd::read_full(&fs::read(packed.join("a.luabnd")).unwrap()).unwrap();
    let dds = &edited.entries[3].data;
    assert_eq!(&dds[84..88], b"DXT5");
    assert_eq!(
        veyveytool_textures::decode_dds("", dds, 5).unwrap().rgba,
        [0, 255, 0, 255].repeat(15)
    );
}

#[test]
fn a_manifest_only_reaches_into_its_own_folder() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("icons.tpf");
    fs::write(&src, sample_tpf()).unwrap();
    open_file(&src, &dir.path().join("out"), &OpenOptions::default()).unwrap();
    let folder = dir.path().join("out/icons-tpf");
    let manifest = folder.join(manifest::NATIVE_MANIFEST);
    let text = fs::read_to_string(&manifest).unwrap();
    for (from, to) in [
        ("icons.tpf", "../icons.tpf"),
        ("icons.tpf", "..\\\\icons.tpf"),
        ("icons.tpf", "/tmp/icons.tpf"),
        ("icons.tpf", "C:icons.tpf"),
        ("icons.tpf", ".."),
        ("hero_a.dds", "../../icons.tpf"),
        ("hero_a.dds", "/etc/hostname"),
    ] {
        fs::write(&manifest, text.replace(from, to)).unwrap();
        let error = pack_path(&folder, &PackOptions::default()).unwrap_err();
        assert!(
            format!("{error:#}").contains("leads out"),
            "{to}: {error:#}"
        );
    }
    assert_eq!(fs::read(&src).unwrap(), sample_tpf());
}

#[test]
fn names_can_be_written_on_windows_too() {
    for (name, written) in [
        ("N:\\FRPG\\data\\a?.dds", "FRPG/data/a_.dds"),
        ("..\\..\\chr\\aux.tpf", "chr/_aux.tpf"),
        ("com1", "_com1"),
        ("end.", "end._"),
        ("common.lua", "common.lua"),
    ] {
        assert_eq!(
            open::safe_binder_rel(name, 0, 0),
            std::path::Path::new(written)
        );
    }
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
    assert!(rep2.fallbacks.is_empty());
    let packed = fs::read(out.join("world.tpf.dcx")).unwrap();
    assert_eq!(dcx::kind(&packed).as_deref(), Some("KRAK"));
    let tpf = veyveytool_textures::read_tpf_full(&packed).unwrap();
    assert_eq!(tpf.textures[0].name, "world");

    // With only the PNG left, the XML still identifies a modern pack.
    fs::remove_file(witchy_dir.join("world.dds")).unwrap();
    let png = open::encode_png(7, 5, &[255, 0, 0, 255].repeat(35)).unwrap();
    fs::write(witchy_dir.join("world.png"), png).unwrap();
    pack_path(
        &witchy_dir,
        &PackOptions {
            output: Some(out.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    let tpf =
        veyveytool_textures::read_tpf_full(&fs::read(out.join("world.tpf.dcx")).unwrap()).unwrap();
    let texture = &tpf.textures[0];
    assert_eq!((texture.format, texture.mipmaps), (102, 3));
    assert_eq!(&texture.data[128..132], &98u32.to_le_bytes());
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
            data_alignment: 16,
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

#[test]
fn repacks_witchy_named_flags_root_and_yabber_nested_bxf3() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");

    // Real WitchyBND 2.12 style: named <format>, <flags>Flag1</flags>, binder-level <root>.
    let witchy = dir.path().join("c5369-chrbnd-dcx");
    fs::create_dir_all(&witchy).unwrap();
    fs::write(witchy.join("c5369.flver"), b"flver-data").unwrap();
    fs::write(
        witchy.join("_witchy-bnd3.xml"),
        r#"<?xml version="1.0" encoding="utf-8"?>
<bnd3>
  <filename>c5369.chrbnd.dcx</filename>
  <compression>DCX_DFLT_10000_24_9</compression>
  <version>07D7R6</version>
  <format>IDs, Names1, Names2, Compression</format>
  <bigendian>False</bigendian>
  <bitbigendian>False</bitbigendian>
  <unk18>0</unk18>
  <root>N:\FRPG\data\INTERROOT_x64\chr\c5369</root>
  <files>
    <file>
      <flags>Flag1</flags>
      <id>200</id>
      <path>c5369.flver</path>
    </file>
  </files>
</bnd3>"#,
    )
    .unwrap();
    let rep = pack_path(
        &witchy,
        &PackOptions {
            output: Some(out.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rep.packed, 1);
    let parsed = bnd::read_full(&fs::read(out.join("c5369.chrbnd.dcx")).unwrap()).unwrap();
    assert_eq!(parsed.meta.raw_format, 0x74);
    assert_eq!(
        parsed.entries[0].name,
        r"N:\FRPG\data\INTERROOT_x64\chr\c5369\c5369.flver"
    );
    assert_eq!(parsed.entries[0].flags, 0x02);

    // Real Yabber 1.3.1 style: nested <bhd>/<bdt> elements in _yabber-bxf3.xml.
    let yabber = dir.path().join("env-tpfbhd");
    fs::create_dir_all(&yabber).unwrap();
    fs::write(yabber.join("tile0.tpf.dcx"), b"tile-bytes").unwrap();
    fs::write(
        yabber.join("_yabber-bxf3.xml"),
        r#"<?xml version="1.0" encoding="utf-8"?>
<bxf3>
  <bhd>
    <filename>env.tpfbhd</filename>
    <timestamp>07D7R6</timestamp>
  </bhd>
  <bdt>
    <filename>env.tpfbdt</filename>
    <timestamp>07D7R6</timestamp>
  </bdt>
  <files>
    <file>
      <flags>0x40</flags>
      <id>0</id>
      <root>\</root>
      <path>tile0.tpf.dcx</path>
    </file>
  </files>
</bxf3>"#,
    )
    .unwrap();
    let rep2 = pack_path(
        &yabber,
        &PackOptions {
            output: Some(out.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rep2.outputs.len(), 2);
    let parsed_bxf = bnd::read_split_full(
        &fs::read(out.join("env.tpfbhd")).unwrap(),
        &fs::read(out.join("env.tpfbdt")).unwrap(),
    )
    .unwrap();
    assert_eq!(parsed_bxf.entries[0].name, r"\tile0.tpf.dcx");
    assert_eq!(parsed_bxf.entries[0].data, b"tile-bytes");
}

#[test]
fn preserves_ds2_alignment_empty_entries_tpf_gap_fmg_pad_and_param_dedup() {
    // 1. DS2 512-byte BND4 with empty first entry + Japanese UTF-16 entry names.
    let bnd4 = Binder {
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
            data_alignment: 512,
        },
        entries: vec![
            BinderEntryFull {
                id: 0,
                name: r"N:\FDP\msg\アイテム名.fmg".into(),
                flags: 0x02,
                data: Vec::new(),
                uncompressed_size: Some(0),
            },
            BinderEntryFull {
                id: 1,
                name: r"N:\FDP\msg\会話.fmg".into(),
                flags: 0x02,
                data: b"payload".to_vec(),
                uncompressed_size: Some(7),
            },
        ],
    };
    let raw = write_full(&bnd4).unwrap();
    let parsed = bnd::read_full(&raw).unwrap();
    assert_eq!(parsed.meta.data_alignment, 512);
    assert_eq!(write_full(&parsed).unwrap(), raw);

    // 2. DSR TPF with pre_data_pad and mipmaps = 0.
    let tpf = Tpf {
        platform: 0,
        flag2: 3,
        encoding: 2,
        pre_data_pad: 16,
        textures: vec![TpfTexture {
            name: "dsr_tex".into(),
            format: 1,
            tex_type: 0,
            mipmaps: 0,
            flags1: 0,
            float_struct: None,
            data: sample_dds(),
        }],
    };
    let tpf_raw = write_tpf(&tpf).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let rep = open_bytes(
        "dsr.tpf",
        &tpf_raw,
        None,
        &dir.path().join("open"),
        &OpenOptions::default(),
    )
    .unwrap();
    let packed = pack_path(
        &rep.outputs[0],
        &PackOptions {
            output: Some(dir.path().join("pack")),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(fs::read(&packed.outputs[0]).unwrap(), tpf_raw);

    // 3. FMG with trailing zero padding.
    let fmg_raw = Fmg {
        version: 2,
        big_endian: false,
        trailing_zeros: 6,
        entries: vec![FmgEntry {
            id: 10,
            text: Some("Bonfire".into()),
        }],
    }
    .write();
    assert_eq!(Fmg::parse(&fmg_raw).unwrap().write(), fmg_raw);

    // 4. PARAM with deduplicated empty names, trailing hex, and aligned strings_offset.
    let param = ParamTable {
        meta: ParamMeta {
            param_type: "SP_EFFECT_PARAM_ST".into(),
            param_type_pad: 0,
            unk06: 0,
            paramdef_data_version: 4,
            big_endian: false,
            format2d: 0x85,
            format2e: 0x07,
            paramdef_format_version: 0,
            row_size: 4,
            strings_offset_is_eof: false,
            strings_offset_align: 0,
            pre_data_pad: 0,
            dedup_names: true,
            trailing_hex: "0000".into(),
            strings_offset_override: None,
        },
        rows: vec![
            ParamRow {
                id: 1,
                name: Some(String::new()),
                data: vec![1, 2, 3, 4],
            },
            ParamRow {
                id: 2,
                name: Some(String::new()),
                data: vec![5, 6, 7, 8],
            },
        ],
    };
    let param_raw = param.write().unwrap();
    assert_eq!(
        ParamTable::parse(&param_raw).unwrap().write().unwrap(),
        param_raw
    );
}
