//! The Map feature: a pannable, zoomable schematic of every bonfire, boss,
//! NPC, item and route, with filters, marks, goals, notes, live progress and
//! warps. The canvas and the location panel are ordinary panes, so they also
//! work in custom workspaces and pop-out windows.
mod actions;
mod canvas;
mod controls;
mod details;
mod notes;
mod paint;
mod places;

use super::widgets::card_title;
use super::*;
use gpui::component::{menu::DropdownMenu as _, switch::Switch};
use std::{cell::Cell, collections::BTreeSet, rc::Rc};
use veyveytool_core::maps::{
    self, AnnotationTarget, GameEdition, MapPack, MarkerIcon, ProgressState, RouteEndpoint,
    instances::Instances, links, tracking::ObservationState, warp::WarpTarget,
};

/// Which marks the map shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Marks {
    #[default]
    All,
    Open,
    Done,
    Goals,
}

impl Marks {
    const ALL: [Self; 4] = [Self::All, Self::Open, Self::Done, Self::Goals];
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Open => "Open",
            Self::Done => "Done",
            Self::Goals => "Goals",
        }
    }
}

/// Per-game camera, selection and filters.
pub(super) struct View {
    /// World X/Z at the centre of the canvas.
    center: [f32; 2],
    /// Pixels per world unit; 0 until the first fit.
    scale: f32,
    pub(super) selected: Option<usize>,
    hovered: Option<usize>,
    area: Option<String>,
    hidden: BTreeSet<&'static str>,
    pub(super) marks: Marks,
    /// Show every route, or only the selected place's.
    all_routes: bool,
    drag: Option<(Point<Pixels>, [f32; 2], bool)>,
    /// Smoothly move the camera here (world X/Z) after picking a place.
    glide: Option<([f32; 2], std::time::Instant, [f32; 2])>,
    /// Keep fitting the map to the canvas until the user pans or zooms.
    auto: bool,
    /// Estimated schematic positions the player passed through this session.
    trail: Vec<[f32; 2]>,
    pub(super) show_trail: bool,
    /// Canvas size of the last automatic fit.
    fit_size: [f32; 2],
    /// Show the 3D environment viewer instead of the 2D schematic.
    #[cfg(feature = "viewer3d")]
    pub(super) view_3d: bool,
}

impl View {
    /// Whether the 3D viewer is on screen. It stands in for the 2D map in
    /// builds without drawn layouts.
    #[cfg(feature = "viewer3d")]
    pub(super) fn in_3d(&self, game: Game) -> bool {
        super::map3d::game_to_title(game).is_some() && (self.view_3d || !maps::library::HAS_LAYOUTS)
    }
}

impl Default for View {
    fn default() -> Self {
        Self {
            center: [0.; 2],
            scale: 0.,
            selected: None,
            hovered: None,
            area: None,
            // Native geometry and connections are noise on a schematic.
            hidden: ["geometry", "connection"].into_iter().collect(),
            marks: Marks::All,
            all_routes: true,
            drag: None,
            glide: None,
            auto: true,
            fit_size: [0.; 2],
            trail: Vec::new(),
            show_trail: true,
            #[cfg(feature = "viewer3d")]
            view_3d: false,
        }
    }
}

pub(super) struct AreaShape {
    id: String,
    name: String,
    outline: Vec<[f32; 2]>,
    center: [f32; 2],
}

pub(super) struct RouteLine {
    points: Vec<[f32; 2]>,
    one_way: bool,
    from: Option<usize>,
    to: Option<usize>,
}

/// World-space geometry of one pack, built once per game.
pub(super) struct Geometry {
    pub(super) game: GameEdition,
    pub(super) pack: &'static MapPack,
    areas: Vec<AreaShape>,
    routes: Vec<RouteLine>,
    /// World X/Z of each place, in pack order.
    places: Vec<[f32; 2]>,
    min: [f32; 2],
    max: [f32; 2],
    /// Linked destinations by place index, for map membership and coordinates.
    pub(super) anchors: Vec<(usize, maps::warp::Destination)>,
    /// Boss places the pack doesn't link, matched by name to a Travel boss warp.
    boss_warps: HashMap<usize, String>,
    /// What notes attach to for each place, with the place's name.
    pub(super) targets: Vec<(AnnotationTarget, String)>,
}

/// Boss places without a warp link whose name matches exactly one Travel boss warp.
fn boss_warps(
    pack: &MapPack,
    destinations: &HashMap<String, maps::warp::Destination>,
) -> HashMap<usize, String> {
    // "Lud and Zallen" and "Lud & Zallen" are the same boss.
    let key = |name: &str| -> String {
        name.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty() && !w.eq_ignore_ascii_case("and"))
            .flat_map(|w| w.chars().flat_map(char::to_lowercase))
            .collect()
    };
    let mut by_name: HashMap<String, Vec<&str>> = HashMap::new();
    for destination in destinations.values() {
        if destination.kind == maps::warp::DestinationKind::Boss {
            by_name
                .entry(key(&destination.name))
                .or_default()
                .push(&destination.id);
        }
    }
    pack.places
        .iter()
        .enumerate()
        .filter(|(_, p)| p.warp.is_none() && p.kind == "boss")
        .filter_map(|(i, p)| match by_name.get(&key(&p.name))?.as_slice() {
            [only] => Some((i, (*only).to_owned())),
            _ => None,
        })
        .collect()
}

fn world(pack: &MapPack, space: &str, p: [f64; 3]) -> [f32; 2] {
    let mut out = p;
    let mut current = pack.spaces.iter().find(|s| s.id == space);
    let mut guard = 0;
    while let Some(space) = current
        && let Some(origin) = &space.origin
        && guard < 16
    {
        for (i, value) in out.iter_mut().enumerate() {
            *value += origin.coordinates[i];
        }
        current = pack.spaces.iter().find(|s| s.id == origin.space_id);
        guard += 1;
    }
    [out[0] as f32, out[2] as f32]
}

impl Geometry {
    fn build(game: GameEdition) -> anyhow::Result<Self> {
        let pack = maps::library::pack(game)?;
        let places: Vec<[f32; 2]> = pack
            .places
            .iter()
            .map(|p| {
                p.positions
                    .first()
                    .map_or([0.; 2], |pos| world(pack, &pos.space_id, pos.coordinates))
            })
            .collect();
        let index = |id: &str| pack.places.iter().position(|p| p.id == id);
        let endpoint = |e: &RouteEndpoint| -> Option<([f32; 2], Option<usize>)> {
            match e {
                RouteEndpoint::Place { place_id } => index(place_id).map(|i| (places[i], Some(i))),
                RouteEndpoint::Position { position } => {
                    Some((world(pack, &position.space_id, position.coordinates), None))
                }
            }
        };
        let routes = pack
            .routes
            .iter()
            .filter_map(|r| {
                let (a, from) = endpoint(&r.from)?;
                let (b, to) = endpoint(&r.to)?;
                let mut points = vec![a];
                points.extend(
                    r.via
                        .iter()
                        .map(|p| world(pack, &p.space_id, p.coordinates)),
                );
                points.push(b);
                Some(RouteLine {
                    points,
                    one_way: r.one_way,
                    from,
                    to,
                })
            })
            .collect();
        let areas: Vec<AreaShape> = pack
            .layers
            .iter()
            .filter_map(|layer| {
                let outline: Vec<[f32; 2]> = layer
                    .geometry
                    .iter()
                    .find(|g| g.kind == "outline")?
                    .points
                    .iter()
                    .map(|p| world(pack, &layer.space_id, *p))
                    .collect();
                (outline.len() >= 3).then(|| {
                    // Label above the area so it does not sit under its pins.
                    let top = outline.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
                    let x = outline.iter().map(|p| p[0]).sum::<f32>() / outline.len() as f32;
                    AreaShape {
                        id: layer.space_id.clone(),
                        name: layer.name.clone(),
                        center: [x, top],
                        outline,
                    }
                })
            })
            .collect();
        let mut min = [f32::MAX; 2];
        let mut max = [f32::MIN; 2];
        for p in areas.iter().flat_map(|a| &a.outline).chain(&places) {
            for i in 0..2 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        if min[0] > max[0] {
            min = [-50.; 2];
            max = [50.; 2];
        }
        let destinations: HashMap<String, maps::warp::Destination> = maps::warp::destinations(game)
            .into_iter()
            .map(|d| (d.id.clone(), d))
            .collect();
        let anchors = pack
            .places
            .iter()
            .enumerate()
            .filter_map(|(i, p)| match &p.warp {
                Some(WarpTarget::Catalog { destination_id }) => {
                    destinations.get(destination_id).map(|d| (i, d.clone()))
                }
                _ => None,
            })
            .collect();
        let boss_warps = boss_warps(pack, &destinations);
        Ok(Self {
            game,
            pack,
            areas,
            routes,
            places,
            min,
            max,
            anchors,
            targets: pack
                .places
                .iter()
                .filter_map(|p| Some((pack.annotation_target(&p.id).ok()?, p.name.clone())))
                .collect(),
            boss_warps,
        })
    }

    /// Where a place warps to: its own link, or the Travel boss warp of the same name.
    fn warp(&self, index: usize) -> Option<WarpTarget> {
        let place = self.pack.places.get(index)?;
        place.warp.clone().or_else(|| {
            self.boss_warps.get(&index).map(|id| WarpTarget::Catalog {
                destination_id: id.clone(),
            })
        })
    }

    /// The place the player is at, unless it can't be told from others nearby:
    /// not every place has known coordinates. `checkpoint` is the destination
    /// of the bonfire the player last rested at.
    fn place_at(
        &self,
        player: &maps::tracking::PlayerPosition,
        checkpoint: Option<&str>,
    ) -> Option<usize> {
        const NEAR: f64 = 40.;
        let here = || (self.anchors.iter()).filter(|(_, d)| d.map == Some(player.map));
        let nearest = here()
            .filter_map(|(place, d)| {
                let at = d.coordinates?;
                let squared: f64 = (at.iter().zip(player.coords))
                    .map(|(a, b)| (a - f64::from(b)).powi(2))
                    .sum();
                Some((*place, squared.sqrt()))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let mut unknown = here().filter(|(_, d)| d.coordinates.is_none());
        let first = unknown.next();
        if let Some((place, distance)) = nearest
            && (distance < NEAR || first.is_none())
        {
            return Some(place);
        }
        here()
            .find(|(_, d)| Some(d.id.as_str()) == checkpoint)
            .or_else(|| first.filter(|_| unknown.next().is_none()))
            .map(|(place, _)| *place)
    }

    /// Approximate schematic position of the player and the nearest linked
    /// place. Schematic maps are hand drawn, so this blends the places of the
    /// player's native map by inverse distance; with no coordinates in that
    /// map it falls back to the middle of the map's places.
    fn locate(&self, player: &maps::tracking::PlayerPosition) -> Option<([f32; 2], usize)> {
        let here: Vec<&(usize, maps::warp::Destination)> = self
            .anchors
            .iter()
            .filter(|(_, d)| d.map == Some(player.map))
            .collect();
        if here.is_empty() {
            return None;
        }
        let with_coords: Vec<(usize, f64)> = here
            .iter()
            .filter_map(|(i, d)| {
                let c = d.coordinates?;
                let distance = (0..3)
                    .map(|k| (c[k] - f64::from(player.coords[k])).powi(2))
                    .sum::<f64>()
                    .sqrt();
                Some((*i, distance))
            })
            .collect();
        if with_coords.is_empty() {
            let n = here.len() as f32;
            let sum = here.iter().fold([0f32; 2], |acc, (i, _)| {
                [acc[0] + self.places[*i][0], acc[1] + self.places[*i][1]]
            });
            return Some(([sum[0] / n, sum[1] / n], here[0].0));
        }
        let nearest = with_coords
            .iter()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| *i)?;
        // With two or more coordinate anchors, fit native X/Z → schematic X/Z
        // as a similarity (rotation, uniform scale, translation; mirrored if
        // that fits better) so the marker follows the player's movement.
        let pairs: Vec<([f64; 2], [f64; 2])> = here
            .iter()
            .filter_map(|(i, d)| {
                let c = d.coordinates?;
                let s = self.places[*i];
                Some(([c[0], c[2]], [f64::from(s[0]), f64::from(s[1])]))
            })
            .collect();
        if let Some(at) = similarity(
            &pairs,
            [f64::from(player.coords[0]), f64::from(player.coords[2])],
        ) {
            return Some(([at[0] as f32, at[1] as f32], nearest));
        }
        let (mut total, mut point) = (0f64, [0f64; 2]);
        for (i, distance) in &with_coords {
            // Squared falloff: the nearest place dominates once you are close.
            let w = 1. / (distance * distance + 25.);
            total += w;
            point[0] += w * f64::from(self.places[*i][0]);
            point[1] += w * f64::from(self.places[*i][1]);
        }
        Some((
            [(point[0] / total) as f32, (point[1] / total) as f32],
            nearest,
        ))
    }

    fn area_bounds(&self, area: Option<&str>) -> ([f32; 2], [f32; 2]) {
        let Some(area) = area else {
            return (self.min, self.max);
        };
        let mut min = [f32::MAX; 2];
        let mut max = [f32::MIN; 2];
        let points = self
            .areas
            .iter()
            .filter(|a| a.id == area)
            .flat_map(|a| a.outline.iter().copied())
            .chain(
                self.pack
                    .places
                    .iter()
                    .zip(&self.places)
                    .filter(|(p, _)| p.area_id == area)
                    .map(|(_, w)| *w),
            );
        for p in points {
            for i in 0..2 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        if min[0] > max[0] {
            (self.min, self.max)
        } else {
            (min, max)
        }
    }
}

/// Least-squares similarity transform from `pairs` (native → schematic),
/// applied to `point`. Treats points as complex numbers: w = a·z + b, or
/// w = a·conj(z) + b when the drawing is mirrored. `None` when the anchors
/// are too close together or the fitted scale is implausible.
fn similarity(pairs: &[([f64; 2], [f64; 2])], point: [f64; 2]) -> Option<[f64; 2]> {
    if pairs.len() < 2 {
        return None;
    }
    let n = pairs.len() as f64;
    type Pair = ([f64; 2], [f64; 2]);
    let mean = |f: &dyn Fn(&Pair) -> [f64; 2]| {
        let sum = pairs
            .iter()
            .map(f)
            .fold([0.; 2], |a, p| [a[0] + p[0], a[1] + p[1]]);
        [sum[0] / n, sum[1] / n]
    };
    let mut best: Option<(f64, [f64; 2])> = None;
    for mirrored in [false, true] {
        let native = |p: [f64; 2]| if mirrored { [p[0], -p[1]] } else { p };
        let zm = mean(&|(z, _)| native(*z));
        let wm = mean(&|(_, w)| *w);
        let (mut num, mut den) = ([0f64; 2], 0f64);
        for (z, w) in pairs {
            let z = native(*z);
            let (dz, dw) = ([z[0] - zm[0], z[1] - zm[1]], [w[0] - wm[0], w[1] - wm[1]]);
            // dw · conj(dz)
            num[0] += dw[0] * dz[0] + dw[1] * dz[1];
            num[1] += dw[1] * dz[0] - dw[0] * dz[1];
            den += dz[0] * dz[0] + dz[1] * dz[1];
        }
        if den < 1. {
            return None; // anchors on top of each other
        }
        let a = [num[0] / den, num[1] / den];
        let scale = (a[0] * a[0] + a[1] * a[1]).sqrt();
        if !(0.005..=50.).contains(&scale) {
            continue;
        }
        let apply = |z: [f64; 2]| {
            let z = native(z);
            let d = [z[0] - zm[0], z[1] - zm[1]];
            [
                wm[0] + a[0] * d[0] - a[1] * d[1],
                wm[1] + a[0] * d[1] + a[1] * d[0],
            ]
        };
        let residual: f64 = pairs
            .iter()
            .map(|(z, w)| {
                let p = apply(*z);
                (p[0] - w[0]).powi(2) + (p[1] - w[1]).powi(2)
            })
            .sum();
        // Prefer the unmirrored fit unless mirroring is clearly better.
        if best.as_ref().is_none_or(|(r, _)| residual < r * 0.8) {
            best = Some((residual, apply(point)));
        }
    }
    best.map(|(_, p)| p)
}

/// Everything map related the desktop keeps between frames.
#[derive(Default)]
pub(super) struct MapState {
    pub(super) views: HashMap<&'static str, View>,
    pub(super) geometry: HashMap<&'static str, Rc<Geometry>>,
    pub(super) instances: Instances,
    /// Game and PID the worker currently observes.
    pub(super) watched: Option<(Game, u32)>,
    pub(super) notes: HashMap<String, NotesEntry>,
    pub(super) links: HashMap<String, Option<links::Target>>,
    /// Notes were re-attached after a map update; save on the next chance.
    pub(super) reattached: bool,
    #[cfg(feature = "viewer3d")]
    pub(super) map3d: super::map3d::Map3dState,
}

/// Category colour of a marker.
pub(super) fn tint(icon: MarkerIcon) -> u32 {
    match icon {
        MarkerIcon::Bonfire | MarkerIcon::Lamp | MarkerIcon::Grace => 0xf0a04b,
        MarkerIcon::Boss => 0xe5534b,
        MarkerIcon::Enemy => 0xc96b6b,
        MarkerIcon::Npc => 0x6cb6ff,
        MarkerIcon::Item => 0xe0c35c,
        MarkerIcon::Door => 0x9a96a3,
        MarkerIcon::Secret => 0xb083f0,
        MarkerIcon::Covenant => 0x56d4bc,
        MarkerIcon::Landmark => 0x8b949e,
        MarkerIcon::Geometry | MarkerIcon::Connection => 0x6e7681,
    }
}

pub(super) fn icon_name(icon: MarkerIcon) -> &'static str {
    match icon {
        MarkerIcon::Bonfire => "bonfire",
        MarkerIcon::Lamp => "lamp",
        MarkerIcon::Grace => "grace",
        MarkerIcon::Boss => "boss",
        MarkerIcon::Enemy => "enemy",
        MarkerIcon::Npc => "npc",
        MarkerIcon::Item => "item",
        MarkerIcon::Door => "door",
        MarkerIcon::Secret => "secret",
        MarkerIcon::Covenant => "covenant",
        MarkerIcon::Landmark => "landmark",
        MarkerIcon::Geometry => "geometry",
        MarkerIcon::Connection => "connection",
    }
}

fn icon_label(icon: MarkerIcon, game: GameEdition) -> &'static str {
    match icon {
        MarkerIcon::Bonfire | MarkerIcon::Lamp | MarkerIcon::Grace => match game {
            GameEdition::Bloodborne => "Lamps",
            GameEdition::EldenRing => "Graces",
            _ => "Bonfires",
        },
        MarkerIcon::Boss => "Bosses",
        MarkerIcon::Enemy => "Enemies",
        MarkerIcon::Npc => "NPCs",
        MarkerIcon::Item => "Items",
        MarkerIcon::Door => "Doors and shortcuts",
        MarkerIcon::Secret => "Secrets",
        MarkerIcon::Covenant => "Covenants",
        MarkerIcon::Landmark => "Landmarks",
        MarkerIcon::Geometry => "Geometry",
        MarkerIcon::Connection => "Connections",
    }
}

/// An SVG marker icon as an element.
pub(super) fn marker(icon: MarkerIcon, size: f32) -> Svg {
    svg()
        .path(format!("map-icons/{}.svg", icon_name(icon)))
        .size(px(size))
        .text_color(rgb(tint(icon)))
        .flex_shrink_0()
}

/// What "done" means for a kind of place.
fn done_state(kind: &str) -> ProgressState {
    match kind {
        "boss" | "enemy" => ProgressState::Dead,
        "item" => ProgressState::Collected,
        _ => ProgressState::Unlocked,
    }
}

fn done_label(kind: &str) -> &'static str {
    match kind {
        "boss" | "enemy" => "Killed",
        "item" => "Collected",
        "bonfire" | "checkpoint" => "Lit",
        _ => "Visited",
    }
}

fn is_done(state: Option<ProgressState>) -> bool {
    matches!(
        state,
        Some(ProgressState::Dead | ProgressState::Collected | ProgressState::Unlocked)
    )
}

fn state_label(state: ProgressState) -> &'static str {
    match state {
        ProgressState::Alive => "Alive",
        ProgressState::Dead => "Killed",
        ProgressState::Present => "Present",
        ProgressState::Collected => "Collected",
        ProgressState::Unlocked => "Lit",
        ProgressState::Locked => "Not lit",
    }
}

/// Marker icon name for a link token id.
fn link_icon(id: &str) -> &'static str {
    let mut parts = id.splitn(3, '|');
    match (parts.next(), parts.next(), parts.next()) {
        (Some("place"), Some(game), Some(place)) => veyveytool_core::custom::GAMES
            .into_iter()
            .find(|g| veyveytool_core::route::game_id(*g) == game)
            .and_then(|g| maps::library::pack(g.into()).ok())
            .and_then(|pack| pack.places.iter().find(|p| p.id == place))
            .map_or("landmark", |p| icon_name(p.icon)),
        _ => "item",
    }
}

/// A stable token id for a note link target.
pub(super) fn link_id(target: &links::Target) -> String {
    match target {
        links::Target::Place { game, place, .. } => {
            format!(
                "place|{}|{}",
                veyveytool_core::route::game_id(game.backend()),
                place.place_id
            )
        }
        links::Target::Item { game, index, .. } => {
            format!("item|{}|{index}", veyveytool_core::route::game_id(*game))
        }
    }
}

impl Desktop {
    pub(super) fn geometry(&mut self, game: Game) -> Option<Rc<Geometry>> {
        if let Some(geometry) = self
            .maps
            .geometry
            .get(veyveytool_core::route::game_id(game))
        {
            return Some(geometry.clone());
        }
        match Geometry::build(game.into()) {
            Ok(geometry) => {
                // Notes follow places a map update renamed (once per game).
                if self
                    .maps
                    .instances
                    .reconcile(geometry.game, &geometry.targets)
                {
                    self.maps.reattached = true;
                }
                let geometry = Rc::new(geometry);
                self.maps
                    .geometry
                    .insert(veyveytool_core::route::game_id(game), geometry.clone());
                Some(geometry)
            }
            Err(error) => {
                self.set_status(format!("Load map: {error:#}"), true);
                None
            }
        }
    }

    pub(super) fn map_view(&mut self, game: Game) -> &mut View {
        self.maps
            .views
            .entry(veyveytool_core::route::game_id(game))
            .or_default()
    }
}

/// Games whose places a note in this scope may link to: the scope's games in
/// run order, or the current game first and then the rest.
pub(super) fn scope_games(
    scope: &veyveytool_core::scope::Scope,
    current: Game,
) -> Vec<GameEdition> {
    let mut games: Vec<Game> = scope
        .games
        .iter()
        .filter_map(|id| {
            veyveytool_core::custom::GAMES
                .into_iter()
                .find(|g| veyveytool_core::route::game_id(*g) == id)
        })
        .collect();
    if games.is_empty() {
        games.push(current);
        games.extend(
            veyveytool_core::custom::GAMES
                .into_iter()
                .filter(|g| *g != current),
        );
    }
    games.into_iter().map(GameEdition::from).collect()
}

#[derive(Clone, Debug)]
pub(super) enum MapAction {
    Select(Game, Option<usize>, bool),
    Zoom(Game, f32),
    Fit(Game),
    Category(Game, &'static str),
    ShowAll(Game),
    Only(Game, &'static str),
    Area(Game, Option<String>),
    Marks(Game, Marks),
    Routes(Game),
    Trail(Game),
    ClearTrail(Game),
    FindMe(Game),
    Find(Game),
    Warp(Game, usize),
    WarpTarget(Game, WarpTarget),
    Mark(Game, usize, Option<ProgressState>),
    Goal(Game, usize),
    Instance(Game, u64),
    NewInstance(Game),
    DeleteInstance(u64),
    /// Remove note `index` of instance `id` (one whose place left the map).
    RemoveNote(u64, usize),
}

/// Which note a picked `[[link]]` goes into.
#[derive(Clone, Copy, Debug)]
pub(super) enum LinkTarget {
    Workspace(u64),
    Place(Game, usize),
}

/// What the run/category/tag editor is editing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ScopeTarget {
    Workspace(u64),
    MapInstance(u64),
}

#[cfg(test)]
mod tests {
    use super::{GameEdition, Geometry, WarpTarget};

    #[test]
    fn a_boss_with_known_coordinates_isnt_nearer_than_the_bonfire() {
        let geometry = Geometry::build(GameEdition::DarkSoulsRemastered).unwrap();
        let place = |coords, map, checkpoint| {
            let player = veyveytool_core::maps::tracking::PlayerPosition { coords, map };
            let place = geometry.place_at(&player, checkpoint)?;
            Some(geometry.pack.places[place].id.as_str())
        };
        // Read from the game, standing at both bonfires.
        let burg = ([0.105, -10.02, -59.165], [10, 1, 0, 0]);
        assert_eq!(
            place(burg.0, burg.1, Some("location:1012962:checkpoint")),
            Some("bonfire-undead-burg")
        );
        assert_ne!(place(burg.0, burg.1, None), Some("boss-taurus-demon"));
        assert_eq!(
            place(
                [-47.04, -59.78, 52.78],
                [10, 2, 0, 0],
                Some("location:1022960:checkpoint")
            ),
            Some("bonfire-firelink-shrine")
        );
    }

    #[test]
    fn boss_places_reuse_travel_boss_warps() {
        let mut gained = 0;
        for game in [
            GameEdition::DarkSoulsRemastered,
            GameEdition::DarkSouls2Scholar,
            GameEdition::DarkSouls3,
            GameEdition::EldenRing,
        ] {
            let Ok(geometry) = Geometry::build(game) else {
                continue;
            };
            let bosses = geometry
                .pack
                .places
                .iter()
                .filter(|p| p.kind == "boss")
                .count();
            let linked = geometry
                .pack
                .places
                .iter()
                .filter(|p| p.kind == "boss" && p.warp.is_some())
                .count();
            println!(
                "{game:?}: {bosses} bosses, {linked} linked, {} matched by name",
                geometry.boss_warps.len()
            );
            gained += geometry.boss_warps.len();
            for (index, id) in &geometry.boss_warps {
                assert!(matches!(
                    geometry.warp(*index),
                    Some(WarpTarget::Catalog { destination_id }) if &destination_id == id
                ));
            }
        }
        assert!(gained > 0);
    }
}
