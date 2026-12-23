use super::{MapLayers, MapMesh};
use crate::{Source, Title};
use anyhow::Result;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::sync::Arc;
use veyveytool_arena::scratch_streaming;
use veyveytool_formats::{bnd, dcx};
use veyveytool_textures::Texture;
use veyveytool_viewport::{Flver, glam::Vec3};

/// Resolve candidate archive/file paths for a map piece, object/asset, or character model.
pub(super) fn resolve_model_path(
    source: &dyn Source,
    title: Title,
    map_id: &str,
    layer: u32,
    model_name: &str,
) -> Option<String> {
    let lower = model_name.to_ascii_lowercase();
    let area = map_id.get(0..3)?; // e.g. "m10"
    let area_num = map_id.get(1..3)?; // e.g. "10"

    let candidates: Vec<String> = match (title, layer) {
        (Title::DarkSoulsRemastered | Title::DarkSoulsPtde, MapLayers::MAP_PIECES) => {
            let full = if lower.ends_with(&format!("a{area_num}")) {
                lower.clone()
            } else {
                format!("{lower}a{area_num}")
            };
            vec![
                format!("/map/{map_id}/{full}.flver.dcx"),
                format!("/map/{map_id}/{full}.flver"),
            ]
        }
        (Title::DarkSouls3, MapLayers::MAP_PIECES) => {
            let suffix = lower.strip_prefix('m').unwrap_or(&lower);
            vec![
                format!("/map/{map_id}/{map_id}_{suffix}.mapbnd.dcx"),
                format!("/map/{map_id}/{map_id}_{suffix}.mapbnd"),
            ]
        }
        (Title::EldenRing, MapLayers::MAP_PIECES) => {
            let suffix = lower.strip_prefix('m').unwrap_or(&lower);
            vec![
                format!("/map/{area}/{map_id}/{map_id}_{suffix}.mapbnd.dcx"),
                format!("/map/{map_id}/{map_id}_{suffix}.mapbnd.dcx"),
            ]
        }
        (Title::EldenRing, MapLayers::OBJECTS) => {
            // AEG099_001 -> /asset/aeg/aeg099/aeg099_001.geombnd.dcx
            if let Some((prefix, _)) = lower.split_once('_') {
                vec![
                    format!("/asset/aeg/{prefix}/{lower}.geombnd.dcx"),
                    format!("/asset/aeg/{prefix}/{lower}_l.geombnd.dcx"),
                ]
            } else {
                vec![format!("/obj/{lower}.objbnd.dcx")]
            }
        }
        (Title::DarkSouls2Scholar, MapLayers::OBJECTS) => vec![format!("/model/obj/{lower}.bnd")],
        (_, MapLayers::OBJECTS) => vec![
            format!("/obj/{lower}.objbnd.dcx"),
            format!("/obj/{lower}.objbnd"),
        ],
        (_, MapLayers::ENEMIES) => vec![
            format!("/chr/{lower}.chrbnd.dcx"),
            format!("/chr/{lower}.chrbnd"),
        ],
        _ => Vec::new(),
    };

    candidates.into_iter().find(|p| source.exists(p))
}

pub(super) fn extract_flver_bytes(raw: &[u8]) -> Option<Vec<u8>> {
    if Flver::is(raw) {
        return Some(raw.to_vec());
    }
    scratch_streaming(|arena| {
        let dec = dcx::decompress_in(raw, arena).ok()?;
        if Flver::is(&dec) {
            return Some(dec.to_vec());
        }
        let mut found = None;
        let _ = bnd::with_entries(&dec, |entries| {
            for entry in entries {
                if found.is_some() {
                    break;
                }
                let name = entry.name();
                let lower = name.to_ascii_lowercase();
                if (lower.ends_with(".flver")
                    || lower.ends_with(".flver.dcx")
                    || lower.ends_with(".flv")
                    || lower.ends_with(".flv.dcx"))
                    && let Ok(inner) = dcx::decompress_in(entry.raw_data, arena)
                    && Flver::is(&inner)
                {
                    found = Some(inner.to_vec());
                }
            }
            Ok(())
        });
        found
    })
}

/// Build a simple unit-cube mesh (centered at origin, half-extent 0.5) used for
/// lightweight enemy markers or collision proxies when full model load is skipped.
pub(super) fn unit_box_mesh(layer: u32) -> MapMesh {
    let positions = vec![
        [-0.5, 0.0, -0.5],
        [0.5, 0.0, -0.5],
        [0.5, 1.8, -0.5],
        [-0.5, 1.8, -0.5],
        [-0.5, 0.0, 0.5],
        [0.5, 0.0, 0.5],
        [0.5, 1.8, 0.5],
        [-0.5, 1.8, 0.5],
    ];
    let triangles = vec![
        [0, 1, 2],
        [0, 2, 3],
        [4, 6, 5],
        [4, 7, 6],
        [0, 4, 5],
        [0, 5, 1],
        [2, 6, 7],
        [2, 7, 3],
        [0, 3, 7],
        [0, 7, 4],
        [1, 5, 6],
        [1, 6, 2],
    ];
    MapMesh {
        aabb: (Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 1.8, 0.5)),
        positions,
        uvs: Vec::new(),
        triangles,
        texture: None,
        layer,
    }
}

/// Extract the lowercase texture stem from a FLVER material texture path or `.tpf.dcx` entry name.
pub(super) fn texture_stem(path: &str) -> String {
    let base = path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    let base = base.strip_suffix(".dcx").unwrap_or(&base);
    base.rsplit_once('.')
        .map(|(b, _)| b)
        .unwrap_or(base)
        .to_owned()
}

/// The FLVER files of a DS2 map's pieces, keyed by lowercase model name
/// (`m0000`), read from `/model/map/<map>.mapbhd` + `.mapbdt`.
pub(super) fn ds2_map_pieces(
    source: &dyn Source,
    map_id: &str,
    wanted: &rustc_hash::FxHashSet<String>,
) -> FxHashMap<String, Vec<u8>> {
    let mut out = FxHashMap::default();
    let paths = [
        format!("/model/map/{map_id}.mapbhd"),
        format!("/model/map/{map_id}.mapbdt"),
    ];
    let [Ok(bhd), Ok(bdt)]: [Result<Vec<u8>>; 2] = source
        .read_batch(&[paths[0].as_str(), paths[1].as_str()])
        .try_into()
        .unwrap_or_else(|_| [Err(anyhow::anyhow!("")), Err(anyhow::anyhow!(""))])
    else {
        return out;
    };
    let _ = bnd::with_split_entries(&bhd, &bdt, |entries| {
        for entry in entries {
            let name = entry.name();
            let file = name
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(&name)
                .to_ascii_lowercase();
            if wanted.contains(&file)
                && let Some(model) = file.strip_suffix(".flv.dcx")
            {
                out.insert(model.to_owned(), entry.raw_data.to_vec());
            }
        }
        Ok(())
    });
    out
}

/// The texture pack of an Elden Ring asset texture (`aet210_012_a` ->
/// `/asset/aet/aet210/aet210_012.tpf.dcx`).
pub(super) fn aet_texture_pack(stem: &str) -> Option<String> {
    let group = stem.get(0..6)?;
    let id = stem.get(7..10)?;
    (group.starts_with("aet")
        && group[3..].bytes().all(|b| b.is_ascii_digit())
        && stem.as_bytes().get(6) == Some(&b'_')
        && id.bytes().all(|b| b.is_ascii_digit()))
    .then(|| format!("/asset/aet/{group}/{group}_{id}.tpf.dcx"))
}

/// Load a map's texture packs in parallel (for [`MapDetail::FullRes`]) into a
/// lowercase stem -> `Arc<Texture>` dictionary, decoding at `max_texture` mip cap.
pub(super) fn load_map_textures(
    source: &dyn Source,
    title: Title,
    map_id: &str,
    needed_stems: &rustc_hash::FxHashSet<String>,
    max_texture: u32,
) -> FxHashMap<String, Arc<Texture>> {
    let mut out = FxHashMap::default();
    if needed_stems.is_empty() {
        return out;
    }
    let Some(area) = map_id.get(0..3) else {
        return out;
    };
    let mut tpf_paths: Vec<String> = Vec::new();
    match title {
        Title::DarkSoulsRemastered
        | Title::DarkSoulsPtde
        | Title::DarkSouls3
        | Title::EldenRing => {
            for p in source.list(&format!("/map/{area}/")) {
                if p.ends_with(".tpf.dcx") || p.ends_with(".tpf") || p.ends_with(".tpfbhd") {
                    tpf_paths.push(p);
                }
            }
        }
        Title::DarkSouls2Scholar => {
            let pack = format!("/model/map/t{}.tpfbhd", &map_id[1..]);
            if source.exists(&pack) {
                tpf_paths.push(pack);
            }
        }
        _ => {}
    }

    // Elden Ring assets keep their textures per asset: `aet210_012_a` lives in
    // `/asset/aet/aet210/aet210_012.tpf.dcx`.
    if title == Title::EldenRing {
        let mut packs: Vec<String> = needed_stems
            .iter()
            .filter_map(|stem| aet_texture_pack(stem))
            .collect();
        packs.sort_unstable();
        packs.dedup();
        tpf_paths.extend(packs.into_iter().filter(|p| source.exists(p)));
    }

    // Read loose TPFs in one sorted batch.
    let direct_tpfs: Vec<&str> = tpf_paths
        .iter()
        .filter(|p| p.ends_with(".tpf") || p.ends_with(".tpf.dcx"))
        .map(String::as_str)
        .collect();
    let batch = source.read_batch(&direct_tpfs);

    let decoded_lists: Vec<Vec<(String, Arc<Texture>)>> = batch
        .into_par_iter()
        .filter_map(|res| res.ok())
        .map(|bytes| {
            let mut local = Vec::new();
            if let Ok(entries) = veyveytool_textures::tpf(&bytes) {
                for (name, dds) in entries {
                    let stem = texture_stem(&name);
                    if needed_stems.contains(&stem)
                        && let Ok(tex) = veyveytool_textures::decode_dds(&name, &dds, max_texture)
                    {
                        local.push((stem, Arc::new(tex)));
                    }
                }
            }
            local
        })
        .collect();
    for list in decoded_lists {
        for (stem, tex) in list {
            out.entry(stem).or_insert(tex);
        }
    }

    // Handle split `.tpfbhd` + `.tpfbdt` (Elden Ring & DS3).
    let bhd_paths: Vec<&str> = tpf_paths
        .iter()
        .filter(|p| p.ends_with(".tpfbhd"))
        .map(String::as_str)
        .collect();
    if !bhd_paths.is_empty() {
        let mut pair_paths: Vec<String> = Vec::with_capacity(bhd_paths.len() * 2);
        for &bhd in &bhd_paths {
            pair_paths.push(bhd.to_owned());
            pair_paths.push(format!("{}bdt", &bhd[..bhd.len() - 3]));
        }
        let refs: Vec<&str> = pair_paths.iter().map(String::as_str).collect();
        let raw_pairs = source.read_batch(&refs);
        let pair_decoded: Vec<Vec<(String, Arc<Texture>)>> = raw_pairs
            .as_chunks::<2>()
            .0
            .par_iter()
            .filter_map(|pair| {
                let bhd = pair[0].as_ref().ok()?;
                let bdt = pair[1].as_ref().ok()?;
                let mut local = Vec::new();
                let _ = bnd::with_split_entries(bhd, bdt, |entries| {
                    for entry in entries {
                        let ename = entry.name();
                        let stem = texture_stem(&ename);
                        if needed_stems.contains(&stem)
                            && let Ok(data) = entry.data_cow()
                            && let Ok(tpf_entries) = veyveytool_textures::tpf(&data)
                        {
                            for (tname, dds) in tpf_entries {
                                let tstem = texture_stem(&tname);
                                if needed_stems.contains(&tstem)
                                    && let Ok(tex) =
                                        veyveytool_textures::decode_dds(&tname, &dds, max_texture)
                                {
                                    local.push((tstem, Arc::new(tex)));
                                }
                            }
                        }
                    }
                    Ok(())
                });
                Some(local)
            })
            .collect();
        for list in pair_decoded {
            for (stem, tex) in list {
                out.entry(stem).or_insert(tex);
            }
        }
    }

    out
}
