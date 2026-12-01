//! Regenerate map packs from recorded browser data and optional local game files.
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};
use veyveytool_core::maps::*;

type Point = [f64; 3];
type Names = BTreeMap<String, String>;

#[derive(Deserialize)]
struct Dataset {
    url: String,
    observed_on: String,
    map: SourceMap,
}
#[derive(Deserialize)]
struct SourceMap {
    id: String,
    regions: Vec<Region>,
    pois: Vec<Poi>,
    routes: Vec<SourceRoute>,
}
#[derive(Deserialize)]
struct Region {
    id: String,
    name: Names,
    center: Point,
    outline: Vec<[f64; 2]>,
    #[serde(default)]
    features: Vec<Feature>,
    #[serde(default)]
    zones: Vec<Zone>,
}
#[derive(Deserialize)]
struct Zone {
    id: String,
    name: Names,
}
#[derive(Deserialize)]
struct Feature {
    kind: String,
    points: Vec<Point>,
    zone: Option<String>,
}
#[derive(Deserialize)]
struct Poi {
    id: String,
    name: Names,
    kind: String,
    region: String,
    zone: Option<String>,
    offset: Point,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Endpoint {
    Id(String),
    Point { region: String, offset: Point },
}
#[derive(Deserialize)]
struct SourceRoute {
    id: String,
    kind: String,
    from: Endpoint,
    to: Endpoint,
    #[serde(default, rename = "oneWay")]
    one_way: bool,
    #[serde(default)]
    via: Vec<Point>,
    #[serde(default)]
    requires: Vec<String>,
}
#[derive(Deserialize, Serialize)]
struct NativeMap {
    game: String,
    edition: String,
    map_id: String,
    file: String,
    sha256: String,
    observed_on: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    bucket: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    file_index: Option<usize>,
    #[serde(flatten)]
    data: NativeExport,
}
#[derive(Deserialize, Serialize)]
struct NativeExport {
    format: String,
    parts: Vec<NativePart>,
}
#[derive(Deserialize, Serialize)]
struct NativePart {
    offset: usize,
    name: String,
    #[serde(rename = "type")]
    kind: u32,
    model_index: i32,
    position: Point,
    rotation_degrees: Point,
    scale: Point,
    entity_id: Option<i32>,
}
#[derive(Deserialize)]
struct Header {
    buckets: Vec<Bucket>,
}
#[derive(Deserialize)]
struct Bucket {
    index: usize,
    files: Vec<FileEntry>,
}
#[derive(Deserialize)]
struct FileEntry {
    index: usize,
    path_hash: String,
}

#[derive(Serialize)]
struct CatalogEntry {
    id: String,
    game: GameEdition,
    path: String,
    sha256: String,
    places: usize,
    routes: usize,
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_slice(&fs::read(path).with_context(|| path.display().to_string())?)
        .with_context(|| format!("Decode {}", path.display()))
}
fn write<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    fs::write(path, bytes).with_context(|| format!("Write {}", path.display()))
}
fn sha256(path: &Path) -> Result<String> {
    let output = Command::new("sha256sum")
        .arg(path)
        .output()
        .context("Run sha256sum")?;
    ensure!(
        output.status.success(),
        "sha256sum: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout)?;
    let hash = text.split_whitespace().next().context("Missing SHA-256")?;
    ensure!(
        hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid SHA-256"
    );
    Ok(hash.into())
}
fn run<T: DeserializeOwned>(nuxe: &Path, args: &[&str]) -> Result<T> {
    let output = Command::new(nuxe)
        .args(args)
        .output()
        .with_context(|| format!("Run {}", nuxe.display()))?;
    ensure!(
        output.status.success(),
        "nuxe {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).context("Decode nuxe output")
}
fn path_text(path: &Path) -> Result<&str> {
    path.to_str().context("Path is not UTF-8")
}
fn english(names: &Names) -> Result<String> {
    names.get("en").cloned().context("Missing English name")
}
fn evidence(source: &str, record: &str) -> Evidence {
    Evidence {
        source_id: source.into(),
        record: record.into(),
    }
}
fn schematic(space: &str, coordinates: Point) -> Position {
    Position {
        space_id: space.into(),
        coordinates,
        accuracy: Accuracy::Schematic,
    }
}
fn edition(id: &str) -> Result<GameEdition> {
    Ok(match id {
        "ds1" => GameEdition::DarkSoulsRemastered,
        "ds2" => GameEdition::DarkSouls2Scholar,
        "ds3" => GameEdition::DarkSouls3,
        "bloodborne" => GameEdition::Bloodborne,
        "elden-ring" => GameEdition::EldenRing,
        _ => bail!("Unknown source game: {id}"),
    })
}
fn source_pack(id: &str, dataset: Dataset, hash: &str) -> Result<MapPack> {
    ensure!(
        dataset.map.id == id,
        "Snapshot game ID does not match its filename"
    );
    let mut pack = MapPack {
        schema_version: SCHEMA_VERSION,
        id: format!("dsmap:{id}"),
        game: edition(id)?,
        sources: vec![Source {
            id: "dsmap".into(),
            uri: dataset.url,
            observed_on: dataset.observed_on,
            sha256: Some(hash.into()),
            reuse: Reuse::Unspecified,
        }],
        spaces: vec![CoordinateSpace {
            id: "world".into(),
            kind: SpaceKind::Schematic,
            map_id: None,
            origin: None,
        }],
        layers: vec![],
        places: vec![],
        routes: vec![],
        surfaces: vec![],
        calibrations: vec![],
    };
    let source = dataset.map;
    for region in &source.regions {
        ensure!(
            region.features.iter().all(|f| f
                .zone
                .as_ref()
                .is_none_or(|id| region.zones.iter().any(|z| &z.id == id))),
            "Unknown feature floor in {}",
            region.id
        );
        pack.spaces.push(CoordinateSpace {
            id: region.id.clone(),
            kind: SpaceKind::Schematic,
            map_id: None,
            origin: Some(schematic("world", region.center)),
        });
        let geometry = region.outline.iter().map(|p| [p[0], 0., p[1]]).collect();
        let mut layer = Layer {
            id: region.id.clone(),
            name: english(&region.name)?,
            space_id: region.id.clone(),
            floor_id: None,
            geometry: vec![Geometry {
                kind: "outline".into(),
                points: geometry,
            }],
            asset: None,
            evidence: evidence("dsmap", &region.id),
        };
        layer.geometry.extend(
            region
                .features
                .iter()
                .filter(|f| f.zone.is_none())
                .map(|f| Geometry {
                    kind: f.kind.clone(),
                    points: f.points.clone(),
                }),
        );
        pack.layers.push(layer);
        for zone in &region.zones {
            pack.layers.push(Layer {
                id: format!("{}:{}", region.id, zone.id),
                name: english(&zone.name)?,
                space_id: region.id.clone(),
                floor_id: Some(zone.id.clone()),
                geometry: region
                    .features
                    .iter()
                    .filter(|f| f.zone.as_ref() == Some(&zone.id))
                    .map(|f| Geometry {
                        kind: f.kind.clone(),
                        points: f.points.clone(),
                    })
                    .collect(),
                asset: None,
                evidence: evidence("dsmap", &format!("{}/zones/{}", region.id, zone.id)),
            });
        }
    }
    for p in &source.pois {
        let region = source
            .regions
            .iter()
            .find(|r| r.id == p.region)
            .context("Unknown place region")?;
        ensure!(
            p.zone
                .as_ref()
                .is_none_or(|id| region.zones.iter().any(|z| &z.id == id)),
            "Unknown place floor: {}",
            p.id
        );
        pack.places.push(Place {
            id: p.id.clone(),
            name: english(&p.name)?,
            kind: p.kind.clone(),
            icon: MarkerIcon::for_place(pack.game, &p.kind),
            area_id: p.region.clone(),
            floor_id: p.zone.clone(),
            positions: vec![schematic(&p.region, p.offset)],
            bindings: vec![],
            evidence: evidence("dsmap", &p.id),
            warp: None,
        });
    }
    let endpoint = |e: Endpoint| -> Result<RouteEndpoint> {
        Ok(match e {
            Endpoint::Id(id) if source.pois.iter().any(|p| p.id == id) => {
                RouteEndpoint::Place { place_id: id }
            }
            Endpoint::Id(id) => {
                ensure!(
                    source.regions.iter().any(|r| r.id == id),
                    "Unknown endpoint: {id}"
                );
                RouteEndpoint::Position {
                    position: schematic(&id, [0.; 3]),
                }
            }
            Endpoint::Point { region, offset } => RouteEndpoint::Position {
                position: schematic(&region, offset),
            },
        })
    };
    for r in source.routes {
        pack.routes.push(Route {
            evidence: evidence("dsmap", &r.id),
            id: r.id,
            kind: r.kind,
            from: endpoint(r.from)?,
            to: endpoint(r.to)?,
            one_way: r.one_way,
            via: r.via.into_iter().map(|p| schematic("world", p)).collect(),
            requirements: r.requires,
        });
    }
    let destinations = warp::destinations(pack.game);
    for place in &mut pack.places {
        let kind = match place.kind.as_str() {
            "boss" => Some(warp::DestinationKind::Boss),
            "bonfire" => Some(warp::DestinationKind::Checkpoint),
            _ => None,
        };
        let matching: Vec<_> = destinations
            .iter()
            .filter(|d| Some(d.kind) == kind && d.name.eq_ignore_ascii_case(&place.name))
            .collect();
        if let [destination] = matching.as_slice() {
            place.warp = Some(warp::WarpTarget::Catalog {
                destination_id: destination.id.clone(),
            });
        }
    }
    pack.validate()?;
    Ok(pack)
}

fn native_packs(records: BTreeMap<String, NativeMap>) -> Result<Vec<MapPack>> {
    let mut packs = BTreeMap::<String, MapPack>::new();
    for (key, map) in records {
        let (id, game) = match map.edition.as_str() {
            "remastered" => ("native:dsr", GameEdition::DarkSoulsRemastered),
            "scholar" => ("native:ds2-scholar", GameEdition::DarkSouls2Scholar),
            _ => bail!("Unknown native edition: {}", map.edition),
        };
        ensure!(
            match game {
                GameEdition::DarkSoulsRemastered =>
                    map.game == "dark-souls-1" && map.data.format == "ds1",
                GameEdition::DarkSouls2Scholar =>
                    map.game == "dark-souls-2" && map.data.format == "ds2-scholar",
                _ => false,
            },
            "Native game, edition and MSB format disagree: {key}"
        );
        let pack_id = format!("{id}:{}", map.map_id);
        let pack = packs.entry(pack_id.clone()).or_insert_with(|| MapPack {
            schema_version: SCHEMA_VERSION,
            id: pack_id,
            game,
            sources: vec![],
            spaces: vec![],
            layers: vec![],
            places: vec![],
            routes: vec![],
            surfaces: vec![],
            calibrations: vec![],
        });
        pack.sources.push(Source {
            id: key.clone(),
            uri: map.file,
            observed_on: map.observed_on,
            sha256: Some(map.sha256),
            reuse: Reuse::LocalGame,
        });
        pack.spaces.push(CoordinateSpace {
            id: map.map_id.clone(),
            kind: SpaceKind::Game,
            map_id: Some(map.map_id.clone()),
            origin: None,
        });
        let mut names = BTreeMap::<String, usize>::new();
        for (index, p) in map.data.parts.into_iter().enumerate() {
            let occurrence = names.entry(p.name.clone()).or_default();
            let part_id = format!("{}:{}:{}", map.map_id, p.name, occurrence);
            *occurrence += 1;
            let kind = match (game, p.kind) {
                (_, 0) => "map-piece",
                (_, 1) => "object",
                (GameEdition::DarkSoulsRemastered, 2) => "character",
                (GameEdition::DarkSoulsRemastered, 4) => "player-spawn",
                (GameEdition::DarkSoulsRemastered, 5) | (GameEdition::DarkSouls2Scholar, 3) => {
                    "collision"
                }
                (GameEdition::DarkSoulsRemastered, 8) | (GameEdition::DarkSouls2Scholar, 4) => {
                    "navmesh"
                }
                (GameEdition::DarkSoulsRemastered, 9) => "dummy-object",
                (GameEdition::DarkSoulsRemastered, 10) => "dummy-character",
                (GameEdition::DarkSoulsRemastered, 11) | (GameEdition::DarkSouls2Scholar, 5) => {
                    "map-connection"
                }
                _ => "unknown",
            };
            let bindings = p
                .entity_id
                .filter(|n| *n > 0)
                .map(|entity_id| Binding::Entity {
                    map_id: map.map_id.clone(),
                    entity_id,
                })
                .into_iter()
                .collect();
            pack.places.push(Place {
                id: part_id,
                name: p.name,
                kind: kind.into(),
                icon: MarkerIcon::for_place(game, kind),
                area_id: map.map_id.clone(),
                floor_id: None,
                positions: vec![Position {
                    space_id: map.map_id.clone(),
                    coordinates: p.position,
                    accuracy: Accuracy::FilePlacement,
                }],
                bindings,
                evidence: evidence(&key, &format!("parts/{index}")),
                warp: None,
            });
        }
    }
    let result: Vec<_> = packs.into_values().collect();
    for pack in &result {
        pack.validate()?;
    }
    Ok(result)
}

fn capture_native(root: &Path, nuxe: &Path, ds1: Option<&Path>, ds2: Option<&Path>) -> Result<()> {
    let date = Command::new("date").args(["-u", "+%F"]).output()?;
    ensure!(date.status.success(), "Could not read capture date");
    let observed_on = String::from_utf8(date.stdout)?.trim().to_owned();
    let path = root.join("sources/native");
    let mut records = read_native(&path)?;
    let previous: Vec<_> = records.keys().cloned().collect();
    if let Some(game) = ds1 {
        records.retain(|_, m| m.edition != "remastered");
        let directory = game.join("map/MapStudio");
        let mut files = fs::read_dir(&directory)?
            .map(|e| e.map(|e| e.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        files.sort();
        let mut count = 0;
        for file in files {
            let id = file
                .file_stem()
                .and_then(|s| s.to_str())
                .context("Invalid MSB filename")?;
            if file.extension().is_none_or(|s| s != "msb") || id.starts_with("m99_") {
                continue;
            }
            let data = run(nuxe, &["inspect-map", path_text(&file)?, "--game", "ds1"])?;
            records.insert(
                format!("dsr:{id}"),
                NativeMap {
                    game: "dark-souls-1".into(),
                    edition: "remastered".into(),
                    map_id: id.into(),
                    file: format!("map/MapStudio/{id}.msb"),
                    sha256: sha256(&file)?,
                    observed_on: observed_on.clone(),
                    bucket: None,
                    file_index: None,
                    data,
                },
            );
            count += 1;
        }
        ensure!(
            count > 0,
            "No gameplay MSBs found in {}",
            directory.display()
        );
    }
    if let Some(game) = ds2 {
        records.retain(|_, m| m.edition != "scholar");
        let header = game.join("GameDataEbl.bhd");
        let archive = game.join("GameDataEbl.bdt");
        let key = game.join("GameDataKeyCode.pem");
        let parsed: Header = run(
            nuxe,
            &["inspect", path_text(&header)?, "--key", path_text(&key)?],
        )?;
        let mut hashes = BTreeMap::<u32, Vec<(usize, usize)>>::new();
        for bucket in parsed.buckets {
            for file in bucket.files {
                hashes
                    .entry(u32::from_str_radix(&file.path_hash, 16)?)
                    .or_default()
                    .push((bucket.index, file.index));
            }
        }
        let temp = tempfile::tempdir()?;
        let mut count = 0;
        for area in 0..100 {
            for block in 0..100 {
                let id = format!("m{area:02}_{block:02}_00_00");
                let original = format!("/map/{id}/{id}.msb");
                let hash = original
                    .bytes()
                    .fold(0u32, |h, c| h.wrapping_mul(37).wrapping_add(u32::from(c)));
                let Some(entries) = hashes.get(&hash) else {
                    continue;
                };
                ensure!(entries.len() == 1, "Ambiguous DS2 path hash: {original}");
                let (bucket, index) = entries[0];
                let file = temp.path().join(format!("{id}.msb"));
                let args = [
                    "extract",
                    path_text(&header)?,
                    path_text(&archive)?,
                    "--key",
                    path_text(&key)?,
                    "--bucket",
                    &bucket.to_string(),
                    "--file",
                    &index.to_string(),
                    "--output",
                    path_text(&file)?,
                ];
                let status = Command::new(nuxe).args(args).output()?;
                ensure!(
                    status.status.success(),
                    "nuxe extract {original}: {}",
                    String::from_utf8_lossy(&status.stderr)
                );
                let data = run(
                    nuxe,
                    &["inspect-map", path_text(&file)?, "--game", "ds2-scholar"],
                )?;
                records.insert(
                    format!("ds2-scholar:{id}"),
                    NativeMap {
                        game: "dark-souls-2".into(),
                        edition: "scholar".into(),
                        map_id: id,
                        file: original,
                        sha256: sha256(&file)?,
                        observed_on: observed_on.clone(),
                        bucket: Some(bucket),
                        file_index: Some(index),
                        data,
                    },
                );
                count += 1;
            }
        }
        ensure!(
            count > 0,
            "No standard DS2 MSB paths found in {}",
            header.display()
        );
    }
    fs::create_dir_all(&path)?;
    for (id, map) in &records {
        write(&path.join(format!("{}.json", id.replace(':', "-"))), map)?;
    }
    for id in previous {
        if !records.contains_key(&id) {
            fs::remove_file(path.join(format!("{}.json", id.replace(':', "-"))))?;
        }
    }
    Ok(())
}

fn json_files(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut files = fs::read_dir(directory)?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    files.retain(|p| p.extension().is_some_and(|s| s == "json"));
    files.sort();
    Ok(files)
}

fn read_native(directory: &Path) -> Result<BTreeMap<String, NativeMap>> {
    let mut records = BTreeMap::new();
    if directory.exists() {
        for file in json_files(directory)? {
            let map: NativeMap = read(&file)?;
            let prefix = match map.edition.as_str() {
                "remastered" => "dsr",
                "scholar" => "ds2-scholar",
                _ => bail!("Unknown edition"),
            };
            let id = format!("{prefix}:{}", map.map_id);
            ensure!(!records.contains_key(&id), "Duplicate native map: {id}");
            records.insert(id, map);
        }
    }
    Ok(records)
}

fn write_preview(root: &Path, packs: &[MapPack]) -> Result<()> {
    let data:Vec<_>=packs.iter().filter(|p|p.id.starts_with("dsmap:")).map(|pack| {
        let areas:Vec<_>=pack.layers.iter().filter(|l|l.floor_id.is_none()).map(|layer|serde_json::json!({"id":layer.space_id,"name":layer.name,"outline":layer.geometry.iter().find(|g|g.kind=="outline").map(|g|&g.points)})).collect();
        let places:Vec<_>=pack.places.iter().filter_map(|p|p.positions.first().map(|position|serde_json::json!({"id":p.id,"name":p.name,"kind":p.kind,"icon":p.icon,"area":p.area_id,"floor":p.floor_id,"xyz":position.coordinates,"space":position.space_id,"warp":p.warp}))).collect();
        let routes:Vec<_>=pack.routes.iter().map(|r|serde_json::json!({"id":r.id,"kind":r.kind,"from":r.from,"to":r.to,"one_way":r.one_way,"via":r.via})).collect();
        serde_json::json!({"game":pack.game,"areas":areas,"places":places,"spaces":pack.spaces,"routes":routes,"destinations":warp::destinations(pack.game)})
    }).collect();
    let serialized = serde_json::to_string(&data)?.replace('<', "\\u003c");
    let icons: Vec<_> = MarkerIcon::ALL
        .into_iter()
        .map(|icon| (icon, icon.svg()))
        .collect();
    let html = include_str!("map-preview.html")
        .replace("__MAP_DATA__", &serialized)
        .replace(
            "__MAP_ICONS__",
            &serde_json::to_string(&icons)?.replace('<', "\\u003c"),
        );
    ensure!(html.len() < 1_000_000, "Preview exceeds size limit");
    fs::write(
        root.join("map-preview.html"),
        format!(
            "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"></head><body>{html}</body></html>"
        ),
    )?;
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let mut nuxe = None;
    let mut ds1 = None;
    let mut ds2 = None;
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/maps");
    while let Some(arg) = args.next() {
        if arg == "--help" {
            println!(
                "gather_maps [--data-root PATH] [--nuxe PATH --ds1 GAME_ROOT --ds2 GAME_DIRECTORY]\nWithout game paths, rebuild packs from recorded sources. Local inputs are read only."
            );
            return Ok(());
        }
        let value = PathBuf::from(args.next().context("Expected a path after option")?);
        match arg.as_str() {
            "--nuxe" => nuxe = Some(value),
            "--ds1" => ds1 = Some(value),
            "--ds2" => ds2 = Some(value),
            "--data-root" => root = value,
            _ => bail!("Unknown option: {arg}"),
        }
    }
    if ds1.is_some() || ds2.is_some() {
        capture_native(
            &root,
            nuxe.as_deref()
                .context("Local extraction requires --nuxe PATH")?,
            ds1.as_deref(),
            ds2.as_deref(),
        )?;
    }
    let mut packs = Vec::new();
    for snapshot in json_files(&root.join("sources/dsmap"))? {
        let hash = sha256(&snapshot)?;
        let id = snapshot
            .file_stem()
            .and_then(|s| s.to_str())
            .context("Invalid snapshot name")?;
        packs.push(source_pack(id, read(&snapshot)?, &hash)?);
    }
    let native = root.join("sources/native");
    if native.exists() {
        packs.extend(native_packs(read_native(&native)?)?);
    }
    fs::create_dir_all(root.join("packs"))?;
    write_preview(&root, &packs)?;
    let mut catalog = Vec::new();
    for pack in packs {
        let file = root
            .join("packs")
            .join(format!("{}.json", pack.id.replace(':', "-")));
        write(&file, &pack)?;
        catalog.push(CatalogEntry {
            id: pack.id.clone(),
            game: pack.game,
            path: format!(
                "packs/{}",
                file.file_name()
                    .and_then(|s| s.to_str())
                    .context("Invalid pack filename")?
            ),
            sha256: sha256(&file)?,
            places: pack.places.len(),
            routes: pack.routes.len(),
        });
        println!(
            "{}: {} spaces, {} places, {} routes",
            pack.id,
            pack.spaces.len(),
            pack.places.len(),
            pack.routes.len()
        );
    }
    write(&root.join("catalog.json"), &catalog)?;
    let destinations: Vec<_> = GameEdition::ALL
        .into_iter()
        .map(|game| (game, warp::destinations(game)))
        .collect();
    write(
        &root.join("destinations.json"),
        &serde_json::json!({"backend_revision":warp::BACKEND_REVISION,"games":destinations}),
    )?;
    Ok(())
}
