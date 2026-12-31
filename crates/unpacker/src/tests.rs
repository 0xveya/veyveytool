use super::*;

fn archive_with(
    data: &[u8],
    entries: Vec<bhd5::Entry>,
    names: &[(&str, u64)],
) -> (tempfile::TempDir, Archive) {
    let dir = tempfile::tempdir().unwrap();
    let data_path = dir.path().join("Test.bdt");
    std::fs::write(&data_path, data).unwrap();
    let data_file = File::open(&data_path).unwrap();
    let data_len = data.len() as u64;
    let mut buf = String::new();
    let mut pairs = Vec::with_capacity(names.len());
    for &(name, hash) in names {
        let start = buf.len() as u32;
        buf.push_str(name);
        pairs.push((hash, start, name.len() as u32));
    }
    let table = NameTable::from_buf_and_pairs(buf.into_boxed_str(), &pairs);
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
            bucket_offsets: Vec::new(),
            bucket_indexed: false,
        },
        encrypted_header: false,
        names: OnceLock::from(table),
        dict_source: None,
        data_file,
        data_len,
        aes_source: None,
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
        aes_offset: 0,
        aes: None,
    });
    let (dir, first) = archive_with(&[], entries.to_vec(), &[("/chr/b", 2)]);
    let (_other, second) = archive_with(&[], entries.to_vec(), &[("/chr/b", 2), ("/chr/a", 1)]);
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
            aes_offset: 0,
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
    let (_dir, archive) = archive_with(&data, entries, &[]);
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
fn lazy_bhd5_skips_trailing_blocks_and_resolves_aes_on_demand() {
    use aes::cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray};
    use base64::Engine as _;
    use num_bigint::BigUint;

    // Use two 128-bit primes so key size is 32 bytes (plain block = 31 bytes),
    // forcing AES records to span multiple RSA blocks.
    let p = BigUint::from(340_282_366_920_938_463_463_374_607_431_768_211_297u128); // 2^128 - 159
    let q = BigUint::from(340_282_366_920_938_463_463_374_607_431_768_211_283u128); // 2^128 - 173
    let n = &p * &q;
    let phi = (&p - 1u32) * (&q - 1u32);
    let e = BigUint::from(65537u32);
    let d = e.modinv(&phi).expect("e coprime to phi");
    let key_size = n.bits().div_ceil(8) as usize;
    let plain_size = key_size - 1;

    // Encode PKCS#1 RSAPublicKey DER -> PEM.
    fn der_int(v: &BigUint) -> Vec<u8> {
        let mut b = v.to_bytes_be();
        if b.first().is_some_and(|x| x & 0x80 != 0) {
            b.insert(0, 0);
        }
        let mut out = vec![0x02];
        if b.len() < 128 {
            out.push(b.len() as u8);
        } else {
            out.push(0x81);
            out.push(b.len() as u8);
        }
        out.extend(b);
        out
    }
    let body = [der_int(&n), der_int(&e)].concat();
    let mut seq = vec![0x30];
    if body.len() < 128 {
        seq.push(body.len() as u8);
    } else {
        seq.push(0x81);
        seq.push(body.len() as u8);
    }
    seq.extend(body);
    let pem = format!(
        "-----BEGIN RSA PUBLIC KEY-----\n{}\n-----END RSA PUBLIC KEY-----\n",
        base64::engine::general_purpose::STANDARD.encode(&seq)
    );

    // Build a DS3 BHD5 with 1 bucket, 1 encrypted entry, a large padding gap
    // (simulating SHA tables), and an AES record spanning 2 RSA blocks.
    let aes_key = *b"lazy-aes-testkey";
    let payload_plain: Vec<u8> = (0..64u8)
        .map(|i| i.wrapping_mul(13).wrapping_add(7))
        .collect();
    let mut payload_enc = payload_plain.clone();
    let cipher = aes::Aes128::new(GenericArray::from_slice(&aes_key));
    for chunk in payload_enc[16..48].as_chunks_mut::<16>().0 {
        cipher.encrypt_block(GenericArray::from_mut_slice(chunk));
    }

    let buckets_offset = 28u32;
    let entries_offset = buckets_offset + 8;
    let aes_offset = 200u64; // well past the entry table and crossing a 31-byte block edge
    let mut plain_bhd = Vec::new();
    plain_bhd.extend_from_slice(b"BHD5\x01\0\0\0");
    plain_bhd.extend_from_slice(&1i32.to_le_bytes()); // version
    plain_bhd.extend_from_slice(&0i32.to_le_bytes()); // file size
    plain_bhd.extend_from_slice(&1u32.to_le_bytes()); // bucket count
    plain_bhd.extend_from_slice(&buckets_offset.to_le_bytes());
    plain_bhd.extend_from_slice(&0u32.to_le_bytes()); // empty salt
    // Bucket 0: 1 entry at entries_offset
    plain_bhd.extend_from_slice(&1u32.to_le_bytes());
    plain_bhd.extend_from_slice(&entries_offset.to_le_bytes());
    // Entry 0 (DS3 = 40 bytes): hash(4), padded(4), offset(8), sha(8), aes(8), size(8)
    let hash = bhd5::hash("/chr/test.bin", bhd5::Format::DarkSouls3) as u32;
    plain_bhd.extend_from_slice(&hash.to_le_bytes());
    plain_bhd.extend_from_slice(&(payload_enc.len() as i32).to_le_bytes());
    plain_bhd.extend_from_slice(&0u64.to_le_bytes()); // offset in BDT
    plain_bhd.extend_from_slice(&120u64.to_le_bytes()); // dummy SHA offset
    plain_bhd.extend_from_slice(&aes_offset.to_le_bytes());
    plain_bhd.extend_from_slice(&60u64.to_le_bytes()); // exact unpadded size
    // Pad out to aes_offset with garbage (never decrypted during open!)
    plain_bhd.resize(aes_offset as usize, 0xAA);
    // AES record: 16-byte key, range_count=1, range=(16, 48)
    plain_bhd.extend_from_slice(&aes_key);
    plain_bhd.extend_from_slice(&1u32.to_le_bytes());
    plain_bhd.extend_from_slice(&16i64.to_le_bytes());
    plain_bhd.extend_from_slice(&48i64.to_le_bytes());
    let rem = plain_bhd.len() % plain_size;
    if rem != 0 {
        plain_bhd.resize(plain_bhd.len() + plain_size - rem, 0);
    }

    // Encrypt block-by-block with private exponent `d`.
    let mut enc_bhd = Vec::with_capacity((plain_bhd.len() / plain_size) * key_size);
    for chunk in plain_bhd.chunks_exact(plain_size) {
        let c = BigUint::from_bytes_be(chunk).modpow(&d, &n).to_bytes_be();
        let pad = key_size - c.len();
        enc_bhd.extend(std::iter::repeat_n(0u8, pad));
        enc_bhd.extend_from_slice(&c);
    }

    let dir = tempfile::tempdir().unwrap();
    let keys_dir = dir.path().join("keys/DarkSouls3_PC/Key");
    std::fs::create_dir_all(&keys_dir).unwrap();
    std::fs::write(keys_dir.join("Data1.pem"), &pem).unwrap();
    let game_dir = dir.path().join("game");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::write(game_dir.join("Data1.bhd"), &enc_bhd).unwrap();
    std::fs::write(game_dir.join("Data1.bdt"), &payload_enc).unwrap();

    let keys = KeySource {
        dir: Some(dir.path().join("keys")),
    };
    let archive = Archive::open(GameKind::DarkSouls3, &game_dir, "Data1.bhd", &keys).unwrap();
    assert!(archive.encrypted_header);
    assert_eq!(archive.header.entries.len(), 1);
    assert!(archive.header.entries[0].aes.is_none());
    assert_eq!(archive.header.entries[0].aes_offset, aes_offset);

    // Lazy single-entry read resolves AES across RSA blocks and matches plaintext.
    let got = archive.read_entry_fast(&archive.header.entries[0]).unwrap();
    assert_eq!(got, &payload_plain[..60]);
    assert!(archive.is_encrypted(&archive.header.entries[0]));

    // Prefetch + read on a freshly opened archive produces the same bytes.
    let archive2 = Archive::open(GameKind::DarkSouls3, &game_dir, "Data1.bhd", &keys).unwrap();
    archive2.prefetch_aes_blocks(&[0]).unwrap();
    assert_eq!(
        archive2
            .read_entry_fast(&archive2.header.entries[0])
            .unwrap(),
        &payload_plain[..60]
    );
}

#[test]
fn name_table_handles_fast_parallel_and_unnormalized_paths() {
    // Fast parallel path (>128 KiB of already-normalized ASCII lines).
    let mut big = String::with_capacity(160 * 1024);
    for i in 0..5000 {
        big.push_str(&format!("/chr/c{i:04}/model_entry_{i:04}.flver.dcx\n"));
    }
    assert!(big.len() > 128 * 1024);
    let table = NameTable::from_text(big, bhd5::Format::EldenRing);
    for i in [0usize, 42, 2499, 4999] {
        let p = format!("/chr/c{i:04}/model_entry_{i:04}.flver.dcx");
        let h = bhd5::hash(&p, bhd5::Format::EldenRing);
        assert_eq!(table.get(h), Some(p.as_str()));
    }
    assert_eq!(table.get(0xdead_beef_cafe_babe), None);

    // Fallback path with alias prefix, backslashes, uppercase, and Unicode.
    let mixed = "data1:\\Chr\\C1000.chrbnd.dcx\r\n  /Map/M10/テスト.bin  \n\n";
    let table = NameTable::from_text(mixed.to_owned(), bhd5::Format::DarkSouls3);
    assert_eq!(
        table.get(bhd5::hash(
            "/chr/c1000.chrbnd.dcx",
            bhd5::Format::DarkSouls3
        )),
        Some("/chr/c1000.chrbnd.dcx")
    );
    assert_eq!(
        table.get(bhd5::hash("/map/m10/テスト.bin", bhd5::Format::DarkSouls3)),
        Some("/map/m10/テスト.bin")
    );
}

#[test]
fn threads_that_need_the_same_names_never_wait_for_themselves() {
    let game = GameKind::EldenRing;
    let keys = tempfile::tempdir().unwrap();
    let hashes = keys.path().join(game.keys().unwrap()).join("Hash");
    std::fs::create_dir_all(&hashes).unwrap();
    let names: String = (0..20_000)
        .map(|i| format!("/chr/c{i:05}/model_entry_{i:05}.flver.dcx\n"))
        .collect();
    assert!(names.len() > 128 * 1024);
    std::fs::write(hashes.join("Test.txt"), names).unwrap();
    let source = KeySource {
        dir: Some(keys.path().to_owned()),
    };
    let (done, waits) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(8)
            .build()
            .unwrap();
        for _ in 0..60 {
            let (dirs, archives): (Vec<_>, _) = (0..12)
                .map(|_| {
                    let (dir, mut archive) = archive_with(&[], Vec::new(), &[]);
                    archive.names = OnceLock::new();
                    archive.dict_source = Some((game, source.clone()));
                    (dir, archive)
                })
                .unzip();
            let files = GameFiles::from_archives(game, dirs[0].path(), archives);
            let list = || files.list("/chr/");
            pool.install(|| rayon::join(|| rayon::join(list, list), || rayon::join(list, list)));
        }
        done.send(()).unwrap();
    });
    waits
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("the names are read");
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

#[test]
fn update_only_changes_stale_files_and_preserves_extras() {
    use compare::{Cache, State};
    let entries = (1..=4)
        .map(|hash| bhd5::Entry {
            hash,
            bucket: 0,
            index: 0,
            padded_size: 3,
            size: None,
            offset: 0,
            aes_offset: 0,
            aes: None,
        })
        .collect();
    let (dir, archive) = archive_with(b"abc", entries, &[("/a", 1), ("/b", 2), ("/c", 3)]);
    let files = GameFiles::from_archives(GameKind::DarkSouls3, dir.path(), vec![archive]);
    let temp = tempfile::tempdir().unwrap();
    let out = temp.path().join("new");
    let mut cache = Cache::default();
    let options = unpack::Options {
        replace: true,
        ..Default::default()
    };
    let scan = |cache: &mut Cache, options: &unpack::Options| {
        cache.scan(&files, &out, options, &|_, _| {}).unwrap()
    };
    assert_eq!(scan(&mut cache, &options).changes(true).len(), 4);
    assert!(!out.exists());
    std::fs::create_dir(&out).unwrap();
    for (name, data) in [("a", "abc"), ("b", "xyz"), ("c", "x"), ("c.partial", "mod")] {
        std::fs::write(out.join(name), data).unwrap();
    }
    let diff = scan(&mut cache, &options);
    assert_eq!(diff.unnamed, 1);
    assert_eq!(diff.extra, [PathBuf::from("c.partial")]);
    assert_eq!(diff.changes(false).len(), 1);
    assert_eq!(
        diff.entries
            .iter()
            .filter(|i| i.state == State::Different)
            .count(),
        2
    );
    let report = unpack::run(&files, &diff.changes(true), &out, &options, &|_, _| {}).unwrap();
    assert_eq!(report.written, 3);
    assert!(scan(&mut cache, &options).changes(true).is_empty());
    assert_eq!(std::fs::read(out.join("c.partial")).unwrap(), b"mod");
    std::fs::write(out.join("b"), b"xyz").unwrap();
    let filtered = scan(
        &mut cache,
        &unpack::Options {
            filters: vec!["/b".into()],
            ..Default::default()
        },
    );
    assert_eq!(filtered.changes(true).len(), 1);
    assert_eq!(filtered.extra, diff.extra);

    // Only files touched since an earlier comparison are read again.
    let second = std::time::Duration::from_secs(1);
    let later = |ago, different: &[&str]| {
        let mut cache = Cache::default();
        cache.earlier = Some(compare::Earlier {
            at: std::time::SystemTime::now() + second - ago,
            different: different.iter().map(PathBuf::from).collect(),
        });
        scan(&mut cache, &options).changes(true).len()
    };
    assert_eq!(later(second / 2, &[]), 0);
    assert_eq!(later(second / 2, &["b"]), 1);
    assert_eq!(later(second * 60, &[]), 1);
}

#[test]
fn detects_and_lists_loose_dark_souls_remastered_install() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("DarkSoulsRemastered.exe"), []).unwrap();
    std::fs::create_dir_all(dir.path().join("chr")).unwrap();
    std::fs::write(dir.path().join("chr/c1000.chrbnd.dcx"), b"bnd").unwrap();
    let files = GameFiles::open(dir.path(), &KeySource::default()).unwrap();
    assert_eq!(files.game, GameKind::DarkSoulsRemastered);
    assert!(files.game.is_loose());
    assert!(files.is_loose());
    let paths: Vec<_> = files.loose_entries().into_iter().map(|(p, _)| p).collect();
    assert_eq!(
        paths,
        vec!["/chr/c1000.chrbnd.dcx", "/darksoulsremastered.exe"]
    );
}
