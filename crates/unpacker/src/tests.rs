use super::*;

fn archive_with(data: &[u8], entries: Vec<bhd5::Entry>) -> (tempfile::TempDir, Archive) {
    let dir = tempfile::tempdir().unwrap();
    let data_path = dir.path().join("Test.bdt");
    std::fs::write(&data_path, data).unwrap();
    let data_file = File::open(&data_path).unwrap();
    let data_len = data.len() as u64;
    let archive = Archive {
        name: "Test".into(),
        header_path: dir.path().join("Test.bhd"),
        data_path,
        header: bhd5::Header {
            format: bhd5::Format::DarkSouls3,
            big_endian: false,
            salt: String::new(),
            buckets: 1,
            entries,
        },
        encrypted_header: false,
        names: HashMap::new(),
        data_file,
        data_len,
    };
    (dir, archive)
}

#[test]
fn list_merges_loose_and_overridden_paths_in_order() {
    let entries = [1, 2, 3].map(|hash| bhd5::Entry {
        hash,
        bucket: 0,
        index: 0,
        padded_size: 0,
        size: None,
        offset: 0,
        aes: None,
    });
    let (dir, mut first) = archive_with(&[], entries.to_vec());
    let (_other, mut second) = archive_with(&[], entries.to_vec());
    first.names.insert(2, "/chr/b".into());
    second.names.insert(2, "/chr/b".into());
    second.names.insert(1, "/chr/a".into());
    std::fs::create_dir(dir.path().join("Chr")).unwrap();
    std::fs::write(dir.path().join("Chr/C"), []).unwrap();
    std::fs::write(dir.path().join("Chr/B"), []).unwrap();
    let files = GameFiles::from_archives(GameKind::DarkSouls3, dir.path(), vec![first, second]);
    assert_eq!(files.list("CHR/"), ["/chr/a", "/chr/b", "/chr/c"]);
}

#[test]
fn streamed_copy_matches_whole_read_across_chunks() {
    // Pseudo-random bytes so wrong decryption or offsets can't match.
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let data: Vec<u8> = (0..(3 << 20) + 4096)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect();
    let entry =
        |offset: u64, padded: u64, size: Option<u64>, ranges: Vec<(i64, i64)>| bhd5::Entry {
            bucket: 0,
            index: 0,
            hash: 1,
            padded_size: padded,
            size,
            offset,
            aes: Some(bhd5::AesInfo {
                key: *b"0123456789abcdef",
                ranges: smallvec::SmallVec::from_vec(ranges),
            }),
        };
    let entries = vec![
        // Ranges that cross both 1 MiB chunk edges off their block grid.
        entry(
            16,
            3 << 20,
            Some((3 << 20) - 5),
            vec![
                (8, 8 + 16 * 100_000),
                (2_000_008, 2_000_008 + 16 * 50_000),
                (-1, -1),
            ],
        ),
        // Unencrypted, shorter than one chunk, exact size inside a block.
        entry(64, 4096, Some(4001), Vec::new()),
    ];
    let (_dir, archive) = archive_with(&data, entries);
    let mut file = File::open(&archive.data_path).unwrap();
    let mut buffer = Vec::new();
    for entry in &archive.header.entries {
        let whole = archive.read_entry(&mut file, entry).unwrap();
        let mut streamed = Vec::new();
        let written = archive
            .copy_entry(&mut file, entry, &mut streamed, &mut buffer, &|| false)
            .unwrap();
        assert_eq!(written as usize, streamed.len());
        assert!(whole == streamed, "streamed bytes differ");
        assert!(buffer.capacity() <= 1 << 20, "one chunk at most");
    }
    // Cancelling stops with the marker error.
    let error = archive
        .copy_entry(
            &mut file,
            &archive.header.entries[0],
            &mut Vec::new(),
            &mut buffer,
            &|| true,
        )
        .unwrap_err();
    assert!(error.is::<Cancelled>());
}

#[test]
fn globs() {
    assert!(glob_match("/chr/c2240*", "/chr/c2240.anibnd.dcx"));
    assert!(glob_match("*.luabnd.dcx", "/script/aicommon.luabnd.dcx"));
    assert!(!glob_match("/chr/c22?0.x", "/chr/c2241.x"));
    // Multi-byte UTF-8 characters with `?` and `*`
    assert!(glob_match("a?b", "aéb"));
    assert!(!glob_match("a??b", "aéb"));
    assert!(glob_match("a*é*b", "axxxéyyyb"));
    assert!(!glob_match("aéb", "aèb"));
    assert!(glob_match("*テスト*", "/path/テスト_file.bin"));
    assert!(glob_match("*", ""));
    assert!(glob_match("***", ""));
}

#[test]
fn bundled_keys_parse() {
    let keys = KeySource::default();
    let pem = keys.key(GameKind::DarkSouls3, Path::new("/nonexistent"), "Data1.bhd");
    if cfg!(feature = "bundled-keys") {
        crypto::RsaKey::from_pem(&pem.expect("bundled key")).unwrap();
        assert!(
            keys.dictionary(GameKind::DarkSouls3, "Data3.bhd")
                .iter()
                .any(|p| p == "/chr/c1000.chrbnd.dcx")
        );
    }
}
