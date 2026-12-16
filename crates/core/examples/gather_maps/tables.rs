//! Compact inputs for the offline schematic map compiler.
use super::*;
use std::io::Write;

fn row<const N: usize>(file: &mut fs::File, columns: [&str; N]) -> Result<()> {
    ensure!(
        columns.iter().all(|s| !s.contains(['\t', '\r', '\n'])),
        "Unexpected delimiter in map row {columns:?}"
    );
    writeln!(file, "{}", columns.join("\t"))?;
    Ok(())
}

fn endpoint(end: &RouteEndpoint) -> Result<(&str, String)> {
    Ok(match end {
        RouteEndpoint::Place { place_id } => (place_id, String::new()),
        RouteEndpoint::Position { position } => (
            &position.space_id,
            serde_json::to_string(&position.coordinates)?,
        ),
    })
}

pub(super) fn write_tables(root: &Path, id: &str, pack: &MapPack) -> Result<()> {
    let dir = root.join("tables").join(id);
    fs::create_dir_all(&dir)?;
    let table = |name: &str| fs::File::create(dir.join(format!("{name}.tsv")));
    let mut source = table("source")?;
    row(&mut source, ["uri", "observed_on", "sha256"])?;
    let info = &pack.sources[0];
    row(
        &mut source,
        [
            &info.uri,
            &info.observed_on,
            info.sha256.as_deref().context("Missing source hash")?,
        ],
    )?;

    let mut layers = table("layers")?;
    let mut geometry = table("geometry")?;
    row(&mut layers, ["area", "floor", "center", "name"])?;
    row(&mut geometry, ["layer", "kind", "points"])?;
    for layer in &pack.layers {
        let center = if layer.floor_id.is_some() {
            String::new()
        } else {
            let origin = pack
                .spaces
                .iter()
                .find(|space| space.id == layer.space_id)
                .and_then(|space| space.origin.as_ref())
                .context("Missing region origin")?;
            serde_json::to_string(&origin.coordinates)?
        };
        row(
            &mut layers,
            [
                &layer.space_id,
                layer.floor_id.as_deref().unwrap_or_default(),
                &center,
                &layer.name,
            ],
        )?;
        for shape in &layer.geometry {
            row(
                &mut geometry,
                [
                    &layer.id,
                    &shape.kind,
                    &serde_json::to_string(&shape.points)?,
                ],
            )?;
        }
    }

    let mut places = table("places")?;
    row(
        &mut places,
        [
            "id",
            "kind",
            "name",
            "area",
            "floor",
            "destination",
            "offset",
        ],
    )?;
    for place in &pack.places {
        let destination = match &place.warp {
            Some(warp::WarpTarget::Catalog { destination_id }) => destination_id.as_str(),
            None => "",
            _ => bail!("Unexpected point warp in schematic"),
        };
        row(
            &mut places,
            [
                &place.id,
                &place.kind,
                &place.name,
                &place.area_id,
                place.floor_id.as_deref().unwrap_or_default(),
                destination,
                &serde_json::to_string(&place.positions[0].coordinates)?,
            ],
        )?;
    }

    let mut routes = table("routes")?;
    row(
        &mut routes,
        [
            "id",
            "kind",
            "from",
            "from_xyz",
            "to",
            "to_xyz",
            "one_way",
            "via",
            "requirements",
        ],
    )?;
    for route in &pack.routes {
        let (from, start) = endpoint(&route.from)?;
        let (to, end) = endpoint(&route.to)?;
        let via: Vec<_> = route.via.iter().map(|pos| pos.coordinates).collect();
        row(
            &mut routes,
            [
                &route.id,
                &route.kind,
                from,
                &start,
                to,
                &end,
                &route.one_way.to_string(),
                &serde_json::to_string(&via)?,
                &serde_json::to_string(&route.requirements)?,
            ],
        )?;
    }
    Ok(())
}
