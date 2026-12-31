use super::*;
use image::{Rgba, RgbaImage};
use std::sync::atomic::AtomicBool;
use veyveytool_formats::{bnd, dcx};
use veyveytool_textures::{Tpf, TpfTexture, read_tpf_full, write_tpf};

/// 2×2 pixels of plain RGBA.
fn dds(value: u8) -> Vec<u8> {
    let mut words = [0u32; 32];
    words[0] = u32::from_le_bytes(*b"DDS ");
    words[1..5].copy_from_slice(&[124, 0x100f, 2, 2]);
    words[5] = 8;
    words[7] = 1;
    words[19..27].copy_from_slice(&[32, 0x41, 0, 32, 0xff, 0xff00, 0xff_0000, 0xff00_0000]);
    words[27] = 0x1000;
    let mut data: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    data.extend([value; 16]);
    data
}

fn texture(name: &str, value: u8) -> TpfTexture {
    TpfTexture {
        name: name.into(),
        format: 0,
        tex_type: 0,
        mipmaps: 1,
        flags1: 0,
        float_struct: None,
        data: dds(value),
    }
}

fn pack(file: &Path, a: u8, b: u8) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let data = write_tpf(&Tpf {
        platform: 0,
        flag2: 3,
        encoding: 1,
        pre_data_pad: 32,
        textures: vec![texture("Title", a), texture("Other", b)],
    })
    .unwrap();
    fs::write(file, dcx::compress_dflt(&data)).unwrap();
}

fn values(file: &Path) -> Vec<u8> {
    let tpf = read_tpf_full(&fs::read(file).unwrap()).unwrap();
    tpf.textures
        .iter()
        .map(|t| picture(&t.data, "dds").unwrap()[(0, 0)][0])
        .collect()
}

fn index(game: &GameFiles, cache: &Path) -> Vec<Target> {
    let mut targets = Vec::new();
    scan(game, cache, &AtomicBool::new(false), |batch| {
        assert!(batch.errors.is_empty(), "{:?}", batch.errors);
        targets.extend(batch.targets);
        true
    })
    .unwrap();
    targets
}

#[test]
fn matching_keeps_unrelated_pictures_apart_and_caches_loose_files() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("game");
    let cache = root.path().join("cache");
    for lang in ["fr", "de"] {
        pack(&dir.join(format!("menu/{lang}/menu_local.tpf.dcx")), 1, 2);
    }
    let unused = dir.join("menu/menu_0.tpf.dcx");
    pack(&unused, 9, 2);
    let game = GameFiles::from_archives(GameKind::DarkSoulsRemastered, &dir, vec![]);
    let targets = index(&game, &cache);
    assert_eq!(targets, index(&game, &cache));
    for name in ["Title (1).png", "Title_edited.png", "title copy.jpg"] {
        let options = groups(&targets, Path::new(name), None);
        assert_eq!(options.len(), 2);
        assert_eq!(options[0].len(), 2);
    }
    assert_eq!(
        groups(
            &targets,
            Path::new("x.png"),
            Some("menu/menu_0.tpf.dcx::Title")
        )[0]
        .len(),
        1
    );
    pack(&unused, 1, 2);
    assert_eq!(
        groups(&index(&game, &cache), Path::new("Title.png"), None).len(),
        1
    );
    scan(&game, &cache, &AtomicBool::new(true), |_| {
        panic!("cancelled")
    })
    .unwrap();
}

#[test]
fn both_menu_qualities_are_one_choice_and_later_copies_are_found() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("game");
    pack(&dir.join("menu/hi/01_common.tpf.dcx"), 1, 2);
    pack(&dir.join("menu/low/01_common.tpf.dcx"), 3, 2);
    pack(&dir.join("parts/title.tpf.dcx"), 1, 5);
    let game = GameFiles::from_archives(GameKind::EldenRing, &dir, vec![]);
    let targets = index(&game, &root.path().join("cache"));
    let first = groups(&targets[..4], Path::new("Title.png"), None);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].len(), 2);
    assert_eq!(copies(&targets, &first[0]).len(), 3);
    let found = search(&targets, "title");
    assert_eq!(found.iter().map(Vec::len).collect::<Vec<_>>(), [2, 1, 1]);
    let mut widths = Vec::new();
    originals(
        &game,
        &[],
        &targets.iter().collect::<Vec<_>>(),
        32,
        |t, p| {
            widths.push((t.file.clone(), p.unwrap().width()));
        },
    );
    assert_eq!(widths.len(), 6);
}

#[test]
fn changes_compose_and_failure_keeps_the_previous_generation() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("game");
    let file = "menu/title.tpf.dcx";
    pack(&dir.join(file), 1, 2);
    let game = GameFiles::from_archives(GameKind::DarkSoulsRemastered, &dir, vec![]);
    let targets = index(&game, &root.path().join("cache"));
    let store = Store(root.path().join("textures"));
    let put = |index: usize, value: u8| {
        let path = root.path().join(format!("{index}.png"));
        fs::write(
            &path,
            png(&RgbaImage::from_pixel(5, 3, Rgba([value; 4]))).unwrap(),
        )
        .unwrap();
        Change::Put(path, vec![targets[index].clone()])
    };
    let both = store.apply(&game, &[], vec![put(0, 7), put(1, 8)]).unwrap();
    let mounted = store.folder(&both).unwrap();
    store.mount(&mounted).unwrap();
    let result = |l: &Library| values(&store.folder(l).unwrap().join(file));
    assert_eq!(result(&both), [7, 8]);
    let other = root.path().join("mod");
    pack(&other.join("Menu/Title.tpf.dcx"), 3, 4);
    let one = store
        .apply(
            &game,
            &[other],
            vec![Change::Toggle(both.items[0].id.clone())],
        )
        .unwrap();
    assert_eq!(result(&one), [3, 8]);
    assert_eq!(values(&mounted.join(file)), [7, 8]);
    assert!(store.mount(&mounted).is_err());
    store.mount(&store.folder(&one).unwrap()).unwrap();
    assert!(!mounted.exists());
    let updated = store.apply(&game, &[], vec![]).unwrap();
    assert_eq!(result(&updated), [1, 8]);
    let mut wrong = targets[0].clone();
    wrong.name = "Missing".into();
    let bad = Change::Put(updated.items[0].source.clone(), vec![wrong]);
    assert!(store.apply(&game, &[], vec![bad]).is_err());
    assert_eq!(store.load().unwrap(), updated);
    assert_eq!(result(&updated), [1, 8]);
    let export = root.path().join("export");
    store.export(&export).unwrap();
    assert_eq!(values(&export.join(file)), [1, 8]);
    let empty = store
        .apply(&game, &[], vec![Change::Remove(both.items[1].id.clone())])
        .unwrap();
    assert!(!store.folder(&empty).unwrap().join(file).exists());
    assert_eq!(values(&dir.join(file)), [1, 2]);
}

fn binder(kind: bnd::BinderKind, name: &str, data: Vec<u8>) -> bnd::Binder {
    let version = "07D7R6".into();
    bnd::Binder {
        meta: bnd::BinderMeta {
            kind,
            version,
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
        entries: vec![bnd::BinderEntryFull {
            id: 100,
            name: name.into(),
            flags: 2,
            data,
            uncompressed_size: None,
        }],
    }
}

#[test]
fn a_character_keeps_its_texture_data_beside_its_binder() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("game");
    pack(&dir.join("loose.tpf"), 4, 3);
    let inner = binder(
        bnd::BinderKind::Bxf4,
        "c1202.tpf",
        fs::read(dir.join("loose.tpf"))?,
    );
    let (head, data) = bnd::write_split_full(&inner)?;
    let outer = binder(bnd::BinderKind::Bnd4, "c1202.chrtpfbhd", head);
    fs::create_dir_all(dir.join("chr"))?;
    let file = "chr/c1202.chrbnd.dcx";
    fs::write(
        dir.join(file),
        dcx::compress_dflt(&bnd::write_full(&outer)?),
    )?;
    fs::write(dir.join("chr/c1202.chrtpfbdt"), data)?;
    let game = GameFiles::from_archives(GameKind::DarkSoulsRemastered, &dir, vec![]);
    let targets = inspect(&game, file)?;
    assert_eq!(targets[0].chain, [0, 0, 0]);
    assert_eq!(original(&game, &[], &targets[0], 32)?[(0, 0)][0], 4);
    let picture = root.path().join("Title.png");
    fs::write(&picture, png(&RgbaImage::from_pixel(2, 2, Rgba([255; 4])))?)?;
    let store = Store(root.path().join("store"));
    store.apply(
        &game,
        &[],
        vec![Change::Put(picture.clone(), vec![targets[0].clone()])],
    )?;
    // Both files move along when only another one changes.
    let other = inspect(&game, "loose.tpf")?;
    let library = store.apply(
        &game,
        &[],
        vec![Change::Put(picture, vec![other[0].clone()])],
    )?;
    let folder = store.folder(&library)?;
    let patched = GameFiles::from_archives(GameKind::DarkSoulsRemastered, &folder, vec![]);
    assert_eq!(original(&patched, &[], &targets[0], 32)?[(0, 0)][0], 255);
    assert_eq!(original(&patched, &[], &targets[1], 32)?[(0, 0)][0], 3);
    Ok(())
}

#[test]
fn a_manifest_points_back_through_a_split_binder() -> Result<()> {
    use veyveytool_unpacker::repack;
    let root = tempfile::tempdir()?;
    let dir = root.path().join("game");
    let other = dir.join("other.tpf.dcx");
    pack(&other, 4, 3);
    let binder = binder(bnd::BinderKind::Bxf4, "inner.tpf.dcx", fs::read(&other)?);
    let (bhd, bdt) = bnd::write_split_full(&binder)?;
    let header = "menu.tpfbhd";
    fs::write(dir.join(header), bhd)?;
    fs::write(dir.join("menu.tpfbdt"), bdt)?;
    let options = repack::OpenOptions {
        textures: repack::TextureFormat::Png,
        ..Default::default()
    };
    repack::open_file(&dir.join(header), root.path(), &options)?;
    let path = root.path().join("menu-tpfbhd/inner-tpf-dcx/Title.png");
    assert!(path.exists());
    let game = GameFiles::from_archives(GameKind::DarkSouls3, &dir, vec![]);
    let targets = index(&game, &root.path().join("cache"));
    let choices = groups(&targets, &path, None);
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].len(), 1);
    assert_eq!(choices[0][0].chain, [0, 0]);
    fs::write(&path, png(&RgbaImage::from_pixel(2, 2, Rgba([255; 4])))?)?;
    let store = Store(root.path().join("store"));
    let result = store.apply(&game, &[], vec![Change::Put(path, choices[0].clone())])?;
    let patched = GameFiles::from_archives(GameKind::DarkSouls3, &store.folder(&result)?, vec![]);
    assert_eq!(original(&patched, &[], &choices[0][0], 32)?[(0, 0)][0], 255);
    assert_eq!(original(&game, &[], &choices[0][0], 32)?[(0, 0)][0], 4);
    Ok(())
}

#[test]
fn what_mods_replace_is_found() {
    let root = tempfile::tempdir().unwrap();
    let (dir, cache) = (root.path().join("game"), root.path().join("cache"));
    let mods = ["first", "second"].map(|name| root.path().join(name));
    for size in ["hi", "low"] {
        pack(&dir.join(format!("menu/{size}/01_common.tpf.dcx")), 1, 2);
        pack(
            &mods[0].join(format!("Menu/{size}/01_Common.tpf.dcx")),
            7,
            2,
        );
    }
    pack(&dir.join("parts/a.tpf.dcx"), 1, 2);
    // The first one's file wins, and the game never loads what it doesn't know.
    pack(&mods[1].join("menu/hi/01_common.tpf.dcx"), 1, 8);
    pack(&mods[1].join("parts/a.tpf.dcx"), 1, 9);
    pack(&mods[1].join("parts/old/a.tpf.dcx"), 5, 5);
    fs::write(mods[1].join("parts/notes.txt"), "x").unwrap();
    let game = GameFiles::from_archives(GameKind::EldenRing, &dir, vec![]);
    let look = || modded(&game, &mods, &cache, &AtomicBool::new(false)).unwrap();
    let found = look();
    let names: Vec<_> = (found.iter())
        .map(|m| (m.of, m.after[0].name.as_str(), m.after.len()))
        .collect();
    assert_eq!(names, [(0, "Title", 2), (1, "Other", 1)]);
    assert_eq!(look(), found);

    let pixel =
        |mods: &[PathBuf], target: &Target| original(&game, mods, target, 32).unwrap()[(0, 0)][0];
    assert_eq!(pixel(&mods, &found[0].after[0]), 7);
    assert_eq!(pixel(&[], found[0].before.as_ref().unwrap()), 1);

    pack(&mods[1].join("parts/a.tpf.dcx"), 1, 2);
    assert_eq!(look().len(), 1);
}
