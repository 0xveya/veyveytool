use super::*;
use std::cell::RefCell;

const MAPS: &str = "\
140000000-140001000 rwxp 00000000 00:1f 17396427                         /games/DARK SOULS REMASTERED/DarkSoulsRemastered.exe
7bfb0000-7bfb1000 r--p 00000000 00:1f 17396425                           /games/DARK SOULS REMASTERED/steam_api64.dll
7bfb1000-7bfec000 r-xp 00001000 00:1f 17396425                           /games/DARK SOULS REMASTERED/steam_api64.dll
6fffffec0000-6fffffec1000 r--p 00000000 00:1f 17407151                   /proton/lib64/wine/x86_64-windows/kernel32.dll
7f0000000000-7f0000001000 r--p 00000000 00:1f 1 /home/me/.cache/veyveytool/overlay/veyveytool-overlay-00ff00ff00ff00ff.dll
7f0000001000-7f0000300000 r-xp 00001000 00:1f 1 /home/me/.cache/veyveytool/overlay/veyveytool-overlay-00ff00ff00ff00ff.dll
7f1000000000-7f1000001000 rw-p 00000000 00:00 0
";

#[test]
fn module_bases_come_from_the_offset_zero_mapping() {
    let modules = modules::parse_maps(MAPS);
    let find = |n: &str| modules.iter().find(|m| m.name == n).map(|m| m.base);
    assert_eq!(find("steam_api64.dll"), Some(0x7bfb0000));
    assert_eq!(find("kernel32.dll"), Some(0x6fffffec0000));
    assert_eq!(
        find("veyveytool-overlay-00ff00ff00ff00ff.dll"),
        Some(0x7f0000000000)
    );
    assert_eq!(
        find("DarkSoulsRemastered.exe"),
        None,
        "only DLLs are listed"
    );
    assert_eq!(modules.len(), 3);
}

#[test]
fn a_module_whose_file_is_gone_is_still_loaded() {
    let maps = MAPS.replace("ff00ff.dll\n", "ff00ff.dll (deleted)\n");
    assert_ne!(maps, MAPS);
    let modules = modules::parse_maps(&maps);
    let overlay = modules.iter().find(|m| m.name.starts_with(FILE_PREFIX));
    assert_eq!(
        overlay.unwrap().name,
        "veyveytool-overlay-00ff00ff00ff00ff.dll"
    );
    assert_eq!(overlay.unwrap().base, 0x7f0000000000);
}

#[cfg(unix)]
#[test]
fn wine_paths_use_the_z_drive() {
    let wide = game_path(Path::new("/home/me/.cache/veyveytool/overlay/x.dll"));
    assert_eq!(
        String::from_utf16_lossy(&wide),
        "Z:\\home\\me\\.cache\\veyveytool\\overlay\\x.dll\0"
    );
}

/// A minimal PE32+ image: one section holding an export directory that
/// names `DllMain` and `VEYVEYTOOL_OVERLAY`.
fn fake_dll() -> Vec<u8> {
    let mut pe = vec![0u8; 0x400];
    pe[..2].copy_from_slice(b"MZ");
    pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    pe[0x80..0x84].copy_from_slice(b"PE\0\0");
    pe[0x86..0x88].copy_from_slice(&1u16.to_le_bytes()); // sections
    pe[0x94..0x96].copy_from_slice(&240u16.to_le_bytes()); // optional header size
    let optional = 0x98;
    pe[optional..optional + 2].copy_from_slice(&0x20bu16.to_le_bytes());
    pe[optional + 112..optional + 116].copy_from_slice(&0x1000u32.to_le_bytes()); // export dir RVA
    let section = optional + 240;
    pe[section..section + 6].copy_from_slice(b".edata");
    pe[section + 8..section + 12].copy_from_slice(&0x200u32.to_le_bytes()); // virtual size
    pe[section + 12..section + 16].copy_from_slice(&0x1000u32.to_le_bytes()); // VA
    pe[section + 16..section + 20].copy_from_slice(&0x200u32.to_le_bytes()); // raw size
    pe[section + 20..section + 24].copy_from_slice(&0x200u32.to_le_bytes()); // raw offset
    // Export directory at file 0x200 (RVA 0x1000).
    let put =
        |pe: &mut Vec<u8>, at: usize, v: u32| pe[at..at + 4].copy_from_slice(&v.to_le_bytes());
    let dir = 0x200;
    put(&mut pe, dir + 20, 2); // functions
    put(&mut pe, dir + 24, 2); // names
    put(&mut pe, dir + 28, 0x1040); // functions RVA
    put(&mut pe, dir + 32, 0x1050); // names RVA
    put(&mut pe, dir + 36, 0x1060); // ordinals RVA
    put(&mut pe, 0x240, 0x2b30);
    put(&mut pe, 0x244, 0x2b9080);
    put(&mut pe, 0x250, 0x1070);
    put(&mut pe, 0x254, 0x1080);
    pe[0x260..0x264].copy_from_slice(&[0, 0, 1, 0]);
    pe[0x270..0x278].copy_from_slice(b"DllMain\0");
    pe[0x280..0x293].copy_from_slice(b"VEYVEYTOOL_OVERLAY\0");
    pe
}

#[test]
fn export_rvas_are_found_by_name() {
    let pe = fake_dll();
    assert_eq!(
        pe::export_rva(&pe, protocol::EXPORT_NAME).unwrap(),
        0x2b9080
    );
    assert_eq!(pe::export_rva(&pe, "DllMain").unwrap(), 0x2b30);
    assert!(pe::export_rva(&pe, "Missing").is_err());
    assert!(pe::export_rva(&pe[..0x100], "DllMain").is_err());
    assert!(pe::export_rva(b"not a pe", "DllMain").is_err());
    // A name that would be past the end of the file, or outside the section.
    for (raw_size, name) in [(0x4000u32, 0x3000u32), (0x200, 0x1200), (0x200, 0xfff)] {
        let mut pe = fake_dll();
        pe[0x198..0x19c].copy_from_slice(&raw_size.to_le_bytes());
        pe[0x250..0x254].copy_from_slice(&name.to_le_bytes());
        assert!(pe::export_rva(&pe, "DllMain").is_err(), "{name:#x}");
    }
    assert_eq!(pe::sections(&pe).unwrap()[0].virtual_address, 0x1000);
}

#[test]
fn the_broken_mingw_tls_relocations_are_dropped() {
    let mut pe = fake_dll();
    let mut put = |at: usize, v: u32| pe[at..at + 4].copy_from_slice(&v.to_le_bytes());
    let directory = |index: usize| 0x98 + 112 + index * 8;
    // One block with a relocation for 0x1008 and one for 0x1190.
    put(directory(5), 0x1100);
    put(directory(5) + 4, 12);
    put(0x300, 0x1000);
    put(0x304, 12);
    put(0x308, 0x3190_a008);
    // The variables start where the section does, and this one is at 0x40.
    put(directory(9), 0x1180);
    put(0x380, 0x1000);
    put(0x390, 0x40);
    let broken = pe.clone();
    assert!(pe::check_relocations(&pe).is_err());
    assert_eq!(pe::drop_tls_relocations(&mut pe).unwrap(), 1);
    pe::check_relocations(&pe).unwrap();
    assert_eq!(pe[0x308..0x30c], [0x08, 0xa0, 0, 0], "the other one stays");
    assert_eq!(pe[0x390], 0x40);
    assert_eq!(pe::drop_tls_relocations(&mut pe).unwrap(), 0);
    // An address, and a file that ends too early.
    let mut address = broken.clone();
    address[0x392] = 1;
    assert!(pe::drop_tls_relocations(&mut address).is_err());
    let mut damaged = broken;
    damaged[0x304] = 0;
    assert!(pe::check_relocations(&damaged).is_err());
}

#[test]
fn bundled_dll_exports_the_buffer_when_present() {
    if let Ok(bytes) = dll() {
        let rva = pe::export_rva(&bytes, protocol::EXPORT_NAME).unwrap();
        assert!(rva > 0);
    }
}

#[test]
fn installs_are_content_addressed() {
    assert_ne!(fnv(b"a"), fnv(b"b"));
    assert_eq!(fnv(b""), 0xcbf2_9ce4_8422_2325);
}

/// The buffer of an overlay loaded at 0 from [`fake_dll`].
struct Loaded(RefCell<Vec<u8>>);

const BUFFER: u64 = 0x2b9080;

impl RemoteMemory for &Loaded {
    fn read(&self, address: u64, buf: &mut [u8]) -> std::io::Result<()> {
        let at = (address - BUFFER) as usize;
        buf.copy_from_slice(&self.0.borrow()[at..at + buf.len()]);
        Ok(())
    }

    fn write(&self, address: u64, bytes: &[u8]) -> std::io::Result<()> {
        let at = (address - BUFFER) as usize;
        self.0.borrow_mut()[at..at + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }
}

#[test]
fn only_an_overlay_that_never_rendered_is_left_behind() {
    use protocol::header;
    let loaded = |frames: u32| {
        let mut buffer = vec![0; protocol::BUFFER_SIZE];
        let head = protocol::header_image(protocol::DEFAULT_SLOT_SIZE);
        buffer[..head.len()].copy_from_slice(&head);
        buffer[header::DLL_FRAMES..][..4].copy_from_slice(&frames.to_le_bytes());
        Loaded(RefCell::new(buffer))
    };
    for (frames, expected) in [(0, Asked::NeverRendered), (9, Asked::Unloads)] {
        let overlay = loaded(frames);
        assert_eq!(ask_to_unload(&overlay, &fake_dll(), 0).unwrap(), expected);
        let control = overlay.0.borrow()[header::CONTROL];
        assert_eq!(u32::from(control), protocol::CONTROL_EJECT);
    }
    // Another version's, which nobody knows how to ask.
    let other = loaded(9);
    other.0.borrow_mut()[header::VERSION] += 1;
    assert!(ask_to_unload(&other, &fake_dll(), 0).is_err());
    assert!(ask_to_unload(&other, b"not a dll", 0).is_err());
}
