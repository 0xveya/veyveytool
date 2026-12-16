//! The Map feature: a pannable, zoomable schematic of every bonfire, boss,
//! NPC, item and route, with filters, marks, goals, notes, live progress and
//! warps. The canvas and the location panel are ordinary panes, so they also
//! work in custom workspaces and pop-out windows.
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
        let pack = maps::library::schematic(game)?;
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
            .and_then(|g| maps::library::schematic(g.into()).ok())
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

    /// The canonical annotation target of a place (shared across aliases).
    fn annotation(geometry: &Geometry, index: usize) -> Option<AnnotationTarget> {
        let place = geometry.pack.places.get(index)?;
        geometry.pack.annotation_target(&place.id).ok()
    }

    pub(super) fn manual(
        &self,
        geometry: &Geometry,
        index: usize,
    ) -> (Option<ProgressState>, bool) {
        let Some(target) = Self::annotation(geometry, index) else {
            return (None, false);
        };
        self.maps
            .instances
            .active(geometry.game)
            .and_then(|i| i.note(&target))
            .map_or((None, false), |n| (n.manual, n.goal))
    }

    /// The automatic observation for a place, when the worker reports one.
    fn observed(&self, geometry: &Geometry, index: usize) -> Option<&ObservationState> {
        let place = geometry.pack.places.get(index)?;
        let map = self.snapshot.map.as_ref()?;
        if map.game != geometry.game {
            return None;
        }
        map.observations
            .iter()
            .find(|o| o.place.place_id == place.id && o.place.pack_id == geometry.pack.id)
            .map(|o| &o.state)
    }

    pub(super) fn effective(&self, geometry: &Geometry, index: usize) -> Option<ProgressState> {
        let (manual, _) = self.manual(geometry, index);
        manual.or(match self.observed(geometry, index) {
            Some(ObservationState::Known { state }) => Some(*state),
            _ => None,
        })
    }

    pub(super) fn select_first_map_match(
        &mut self,
        game: Game,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.map_view(game);
        if let Some(geometry) = self.geometry(game)
            && let Some(index) = self.visible_places(game, &geometry).first().copied()
        {
            self.map_action(MapAction::Select(game, Some(index), true), window, cx);
        }
    }

    /// Indices of the places that pass the current filters.
    pub(super) fn visible_places(&self, game: Game, geometry: &Geometry) -> Vec<usize> {
        let view = self.maps.views.get(veyveytool_core::route::game_id(game));
        let query = self
            .workspace
            .features
            .iter()
            .find(|f| f.context.game == game && f.context.section == Section::Map)
            .map(|f| f.filter.trim().to_owned())
            .unwrap_or_default();
        geometry
            .pack
            .places
            .iter()
            .enumerate()
            .filter(|(index, place)| {
                let Some(view) = view else { return true };
                if view.hidden.contains(icon_name(place.icon)) {
                    return false;
                }
                if view.area.as_ref().is_some_and(|a| *a != place.area_id) {
                    return false;
                }
                if !query.is_empty() && !search::fuzzy_matches(&place.name, &query) {
                    return false;
                }
                // Landmarks crowd the overview; show them once zoomed in.
                if place.icon == MarkerIcon::Landmark
                    && query.is_empty()
                    && view.area.is_none()
                    && view.scale > 0.
                    && view.scale < 2.2
                    && view.selected != Some(*index)
                {
                    return false;
                }
                match view.marks {
                    Marks::All => true,
                    Marks::Open => !is_done(self.effective(geometry, *index)),
                    Marks::Done => is_done(self.effective(geometry, *index)),
                    Marks::Goals => self.manual(geometry, *index).1,
                }
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// Ask the worker to observe every linked place while attached, so kills,
    /// lit bonfires and unlocked graces show up on their own.
    pub(super) fn sync_map_watch(&mut self) {
        let attached = self
            .snapshot
            .game
            .zip(self.snapshot.pid)
            .filter(|_| self.snapshot.connection.is_some());
        if attached == self.maps.watched || self.mock.is_some() {
            return;
        }
        self.maps.watched = attached;
        let Some((game, pid)) = attached else {
            return;
        };
        let Some(geometry) = self.geometry(game) else {
            return;
        };
        let ids: Vec<&str> = geometry
            .pack
            .places
            .iter()
            .filter(|p| matches!(p.warp, Some(WarpTarget::Catalog { .. })))
            .map(|p| p.id.as_str())
            .take(maps::tracking::MAX_WATCHES)
            .collect();
        match geometry.pack.tracking_watches(ids) {
            Ok(watches) if !watches.is_empty() => {
                // Background subscription: not a user action, so it does not
                // block the UI with a pending state.
                if let Err(error) =
                    self.client
                        .send(Request::WatchMap(maps::tracking::WatchRequest {
                            game: geometry.game,
                            expected_pid: pid,
                            watches,
                        }))
                {
                    self.set_status(format!("Observe map: {error:#}"), true);
                }
            }
            Ok(_) => {}
            Err(error) => self.set_status(format!("Observe map: {error:#}"), true),
        }
    }

    /// The player's estimated schematic position for `game`, if known.
    fn player_on_map(&self, game: Game, geometry: &Geometry) -> Option<([f32; 2], usize)> {
        if self.snapshot.game != Some(game) || self.snapshot.connection.is_none() {
            return None;
        }
        geometry.locate(self.snapshot.player.as_ref()?)
    }

    /// Extend the walked trail with the latest position estimate.
    pub(super) fn track_player(&mut self) {
        let Some(game) = self.snapshot.game else {
            return;
        };
        if !self
            .maps
            .geometry
            .contains_key(veyveytool_core::route::game_id(game))
        {
            return;
        }
        let Some(geometry) = self.geometry(game) else {
            return;
        };
        let Some((at, _)) = self.player_on_map(game, &geometry) else {
            return;
        };
        let view = self.map_view(game);
        let moved = view
            .trail
            .last()
            .is_none_or(|last| (last[0] - at[0]).abs() + (last[1] - at[1]).abs() > 0.4);
        if moved {
            view.trail.push(at);
            if view.trail.len() > 4000 {
                view.trail.drain(..1000);
            }
        }
    }

    fn save_instances(&mut self, cx: &mut Context<Self>) {
        self.save_now(super::saver::SaveTarget::MapInstances, cx);
    }

    /// Save typed map notes once typing pauses.
    pub(super) fn schedule_instances_save(&mut self, cx: &mut Context<Self>) {
        self.schedule_save(super::saver::SaveTarget::MapInstances, cx);
    }

    fn execute_map_warp(
        &mut self,
        game: Game,
        edition: GameEdition,
        target: WarpTarget,
        cx: &mut Context<Self>,
    ) {
        match self
            .snapshot
            .pid
            .filter(|_| self.snapshot.game == Some(game))
        {
            Some(pid) => {
                let request = Request::MapWarp(maps::warp::WarpRequest {
                    game: edition,
                    expected_pid: pid,
                    target,
                });
                if self.mock.is_some() {
                    self.request(request);
                } else {
                    // Bring the game forward first (off the UI thread):
                    // you are going there, and DS2 only runs the warp
                    // while its window is in front.
                    self.status = "Warping…".into();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .spawn(async move {
                                let _ = veyveytool_core::agent::focus_game(game);
                            })
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            this.request(request);
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
            None => self.status = format!("Attach to {game} to warp"),
        }
    }

    pub(super) fn map_action(
        &mut self,
        action: MapAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            MapAction::Select(game, index, center) => {
                let geometry = self.geometry(game);
                #[cfg(feature = "viewer3d")]
                {
                    self.maps.map3d.selected = None;
                }
                let view = self.map_view(game);
                view.selected = index;
                #[cfg(feature = "viewer3d")]
                let in_3d = view.view_3d;
                if center
                    && let (Some(index), Some(geometry)) = (index, geometry)
                    && let Some(target) = geometry.places.get(index)
                {
                    let view = self.map_view(game);
                    if let Some(area) = &view.area
                        && geometry.pack.places[index].area_id != *area
                    {
                        view.area = None;
                    }
                    view.glide = Some((view.center, std::time::Instant::now(), *target));
                    view.auto = false;
                    if view.scale < 3. {
                        view.scale = view.scale.max(3.);
                    }
                    #[cfg(feature = "viewer3d")]
                    if in_3d
                        && let Some((_, dest)) = geometry.anchors.iter().find(|(i, _)| *i == index)
                        && let (Some(map_bytes), Some(coords)) = (dest.map, dest.coordinates)
                    {
                        let map_id = super::map3d::format_map_id(map_bytes);
                        let p = [coords[0] as f32, coords[1] as f32, coords[2] as f32];
                        self.map3d_action(
                            super::map3d::Map3dAction::OpenAt(game, map_id, p, None),
                            cx,
                        );
                    }
                }
            }
            MapAction::Zoom(game, factor) => {
                let view = self.map_view(game);
                view.auto = false;
                view.scale = (view.scale * factor).clamp(0.05, 60.);
            }
            MapAction::Fit(game) => {
                let view = self.map_view(game);
                view.scale = 0.;
                view.auto = true;
            }
            MapAction::Category(game, name) => {
                let view = self.map_view(game);
                if !view.hidden.remove(name) {
                    view.hidden.insert(name);
                }
            }
            MapAction::ShowAll(game) => self.map_view(game).hidden.clear(),
            MapAction::Only(game, name) => {
                let view = self.map_view(game);
                view.hidden = MarkerIcon::ALL
                    .iter()
                    .map(|i| icon_name(*i))
                    .filter(|n| *n != name)
                    .collect();
            }
            MapAction::Area(game, area) => {
                let view = self.map_view(game);
                view.area = area;
                view.scale = 0.;
                view.auto = true;
            }
            MapAction::Marks(game, marks) => self.map_view(game).marks = marks,
            MapAction::Trail(game) => {
                let view = self.map_view(game);
                view.show_trail = !view.show_trail;
            }
            MapAction::ClearTrail(game) => self.map_view(game).trail.clear(),
            MapAction::FindMe(game) => {
                let Some(geometry) = self.geometry(game) else {
                    return;
                };
                match self.player_on_map(game, &geometry) {
                    Some((at, _)) => {
                        let view = self.map_view(game);
                        view.auto = false;
                        view.glide = Some((view.center, std::time::Instant::now(), at));
                        view.scale = view.scale.max(4.);
                    }
                    None => {
                        self.status = "The player position is not available on this map yet".into()
                    }
                }
            }
            MapAction::Routes(game) => {
                let view = self.map_view(game);
                view.all_routes = !view.all_routes;
            }
            MapAction::Find(game) => {
                let Some(geometry) = self.geometry(game) else {
                    return;
                };
                let mut order: Vec<usize> = (0..geometry.pack.places.len()).collect();
                // Warpable bonfires and bosses first, landmarks last.
                order.sort_by_key(|i| {
                    let place = &geometry.pack.places[*i];
                    (
                        place.warp.is_none(),
                        !matches!(place.kind.as_str(), "bonfire" | "boss"),
                        place.kind == "landmark",
                    )
                });
                let items = order
                    .into_iter()
                    .map(|index| (index, &geometry.pack.places[index]))
                    .map(|(index, place)| {
                        let area = geometry
                            .areas
                            .iter()
                            .find(|a| a.id == place.area_id)
                            .map_or(place.area_id.as_str(), |a| a.name.as_str());
                        PickItem {
                            title: place.name.clone(),
                            detail: format!("{} · {area}", place.kind),
                            action: Action::Map(MapAction::Select(game, Some(index), true)),
                            game: Some(game),
                        }
                    })
                    .collect();
                self.open_picker(items, "Find a bonfire, boss, item or place…", window, cx);
            }
            MapAction::Warp(game, index) => {
                let Some(geometry) = self.geometry(game) else {
                    return;
                };
                let Some(target) = geometry.warp(index) else {
                    return;
                };
                self.execute_map_warp(game, geometry.game, target, cx);
            }
            MapAction::WarpTarget(game, target) => {
                self.execute_map_warp(game, GameEdition::from(game), target, cx);
            }
            MapAction::Mark(game, index, state) => {
                let Some(geometry) = self.geometry(game) else {
                    return;
                };
                if let Some(target) = Self::annotation(&geometry, index) {
                    self.maps
                        .instances
                        .active_mut(geometry.game)
                        .edit(&target, |n| n.manual = state);
                    self.save_instances(cx);
                }
            }
            MapAction::Goal(game, index) => {
                let Some(geometry) = self.geometry(game) else {
                    return;
                };
                if let Some(target) = Self::annotation(&geometry, index) {
                    self.maps
                        .instances
                        .active_mut(geometry.game)
                        .edit(&target, |n| n.goal = !n.goal);
                    self.save_instances(cx);
                }
            }
            MapAction::Instance(game, id) => {
                self.maps.instances.select(game.into(), id);
                self.maps.notes.clear();
                self.save_instances(cx);
            }
            MapAction::NewInstance(game) => {
                let edition: GameEdition = game.into();
                let count = self.maps.instances.for_game(edition).count();
                let scope =
                    veyveytool_core::scope::Scope::for_game(veyveytool_core::route::game_id(game));
                let id =
                    self.maps
                        .instances
                        .create(edition, format!("Instance {}", count + 1), scope);
                self.maps.notes.clear();
                self.save_instances(cx);
                self.begin_scope_edit(ScopeTarget::MapInstance(id));
            }
            MapAction::RemoveNote(id, index) => {
                if let Some(instance) = self.maps.instances.entries.iter_mut().find(|i| i.id == id)
                    && index < instance.notes.len()
                {
                    instance.notes.remove(index);
                    self.save_instances(cx);
                }
            }
            MapAction::DeleteInstance(id) => {
                self.maps.instances.remove(id);
                self.maps.notes.clear();
                self.save_instances(cx);
            }
        }
        cx.notify();
    }

    /// Open a `[[link]]` from a note: a place opens the map on it, an item
    /// opens Practice → Items.
    pub(super) fn open_link(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut parts = id.splitn(3, '|');
        let (Some(kind), Some(game), Some(rest)) = (parts.next(), parts.next(), parts.next())
        else {
            return;
        };
        let Some(game) = veyveytool_core::custom::GAMES
            .into_iter()
            .find(|g| veyveytool_core::route::game_id(*g) == game)
        else {
            return;
        };
        if game != self.context().game && self.snapshot.connection.is_some() {
            self.status = format!("Detach to open {game}");
            cx.notify();
            return;
        }
        match kind {
            "place" => {
                let Some(geometry) = self.geometry(game) else {
                    return;
                };
                let index = geometry.pack.places.iter().position(|p| p.id == rest);
                self.action(Action::Go(Destination::Game(game)), window, cx);
                self.go(Location {
                    tab: Tab::Practice,
                    context: FeatureContext {
                        game,
                        section: Section::Map,
                    },
                });
                self.map_action(MapAction::Select(game, index, true), window, cx);
            }
            "item" => {
                if let Ok(index) = rest.parse::<usize>() {
                    self.go(Location {
                        tab: Tab::Practice,
                        context: FeatureContext {
                            game,
                            section: Section::Items,
                        },
                    });
                    self.workspace.feature_mut().reveal(Library::Items, index);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Resolve note links with a cache (fuzzy item matching is not free).
    pub(super) fn resolve_links(
        &mut self,
        games: &[GameEdition],
        text: &str,
    ) -> Vec<(std::ops::Range<usize>, links::Target)> {
        let key_games: String = games.iter().map(|g| format!("{g:?}")).collect();
        links::parse(text)
            .into_iter()
            .filter_map(|(range, inner)| {
                let key = format!("{key_games}|{inner}");
                let target = self
                    .maps
                    .links
                    .entry(key)
                    .or_insert_with(|| links::resolve(games, inner))
                    .clone()?;
                Some((range, target))
            })
            .collect()
    }

    /// Turn every resolved `[[link]]` in a note into a clickable token.
    pub(super) fn refresh_note_tokens(
        &mut self,
        state: &Entity<gpui::component::input::TextareaState>,
        games: &[GameEdition],
        cx: &mut Context<Self>,
    ) {
        use gpui::base::input::{InlineToken, InputContent};
        let text = state.read(cx).value().to_string();
        let mut content = InputContent::new(text.clone());
        for (range, target) in self.resolve_links(games, &text) {
            let token = InlineToken::new(link_id(&target), text[range.clone()].to_owned())
                .with_label(target.name().to_owned());
            if let Ok(next) = content.clone().with_token(range, token) {
                content = next;
            }
        }
        state.update(cx, |state, cx| {
            // A token may not cut through the caret while typing; retry later.
            let _ = state.set_tokens(content, cx);
        });
    }

    /// Notes that link to `place` (workspace notes and other map notes).
    fn backlinks(&mut self, geometry: &Geometry, index: usize) -> Vec<(String, Action)> {
        let Some(place) = geometry.pack.places.get(index) else {
            return Vec::new();
        };
        let game = geometry.game.backend();
        let mut found = Vec::new();
        let workspaces: Vec<(u64, String, String, Vec<GameEdition>)> = self
            .custom
            .entries
            .iter()
            .map(|w| {
                let games = scope_games(&w.scope(), game);
                (w.id, w.name.clone(), w.notes.clone(), games)
            })
            .collect();
        for (id, name, notes, games) in workspaces {
            if self
                .resolve_links(&games, &notes)
                .iter()
                .any(|(_, t)| matches!(t, links::Target::Place { place: r, .. } if r.place_id == place.id))
            {
                found.push((format!("Workspace · {name}"), Action::OpenCustom(id)));
            }
        }
        let notes: Vec<(AnnotationTarget, String)> = self
            .maps
            .instances
            .active(geometry.game)
            .map(|i| {
                i.notes
                    .iter()
                    .map(|n| (n.target.clone(), n.note.clone()))
                    .collect()
            })
            .unwrap_or_default();
        for (target, note) in notes {
            if self
                .resolve_links(&[geometry.game], &note)
                .iter()
                .any(|(_, t)| matches!(t, links::Target::Place { place: r, .. } if r.place_id == place.id))
            {
                let from = geometry
                    .pack
                    .places
                    .iter()
                    .position(|p| geometry.pack.annotation_target(&p.id).ok().as_ref() == Some(&target));
                if let Some(from) = from.filter(|f| *f != index) {
                    found.push((
                        format!("Note on {}", geometry.pack.places[from].name),
                        Action::Map(MapAction::Select(game, Some(from), true)),
                    ));
                }
            }
        }
        found
    }

    /// The map canvas pane body.
    pub(super) fn map_canvas(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let game = context.game;
        #[cfg(feature = "viewer3d")]
        if self.map_view(game).view_3d {
            return self.map3d_canvas(game, window, cx);
        }
        let Some(geometry) = self.geometry(game) else {
            return muted("This map could not be loaded.").into_any_element();
        };
        if std::mem::take(&mut self.maps.reattached) {
            self.save_instances(cx);
        }
        let visible = self.visible_places(game, &geometry);
        let hit_visible = visible.clone();
        let shown = visible.len();
        let accent = self.appearance.accent();
        let key = format!(
            "map-canvas-{game:?}-{:?}",
            window.window_handle().window_id()
        );
        let bounds_cell = self
            .bounds
            .entry(key.clone())
            .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
            .clone();
        // Advance a camera glide toward a picked place.
        {
            let view = self.map_view(game);
            if let Some((from, start, to)) = view.glide {
                let t = (start.elapsed().as_secs_f32() / 0.35).min(1.);
                let e = 1. - (1. - t).powi(3);
                view.center = [
                    from[0] + (to[0] - from[0]) * e,
                    from[1] + (to[1] - from[1]) * e,
                ];
                if t >= 1. {
                    view.glide = None;
                } else {
                    window.request_animation_frame();
                }
            }
        }
        let states: Vec<(Option<ProgressState>, bool)> = visible
            .iter()
            .map(|i| (self.effective(&geometry, *i), self.manual(&geometry, *i).1))
            .collect();
        let view = self
            .maps
            .views
            .entry(veyveytool_core::route::game_id(game))
            .or_default();
        let selected = view.selected;
        let hovered = view.hovered;
        let area = view.area.clone();
        let all_routes = view.all_routes;
        let camera = (view.center, view.scale);
        let auto = (view.auto, view.fit_size);
        let fit_bounds = geometry.area_bounds(area.as_deref());
        let trail = if view.show_trail {
            view.trail.clone()
        } else {
            Vec::new()
        };
        let player = self.player_on_map(game, &geometry);
        let paint_geometry = geometry.clone();
        let desktop = cx.entity().downgrade();
        let capture = bounds_cell.clone();
        let canvas = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, cx| {
                capture.set(bounds);
                let geometry = paint_geometry;
                let (mut center, mut scale) = camera;
                let view_size = bounds.size;
                let now = [f32::from(view_size.width), f32::from(view_size.height)];
                if (scale <= 0. || (auto.0 && now != auto.1)) && now[0] > 1. {
                    let (min, max) = fit_bounds;
                    let w = (max[0] - min[0]).max(20.);
                    let h = (max[1] - min[1]).max(20.);
                    scale = (f32::from(view_size.width) / w).min(f32::from(view_size.height) / h)
                        * 0.88;
                    center = [(min[0] + max[0]) / 2., (min[1] + max[1]) / 2.];
                    if let Some(desktop) = desktop.upgrade() {
                        desktop.update(cx, |this, _| {
                            let view = this.map_view(game);
                            view.scale = scale;
                            view.center = center;
                            view.fit_size = now;
                        });
                    }
                    // Filters that depend on zoom need one more frame.
                    window.request_animation_frame();
                }
                let origin = bounds.origin;
                let half = point(view_size.width / 2., view_size.height / 2.);
                let to_screen = |p: [f32; 2]| -> Point<Pixels> {
                    point(
                        origin.x + half.x + px((p[0] - center[0]) * scale),
                        origin.y + half.y - px((p[1] - center[1]) * scale),
                    )
                };
                window.paint_quad(fill(bounds, rgb(0x0c0c0f)));
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    // Areas: soft fills with an outline; the selected area pops.
                    for shape in &geometry.areas {
                        let mut path = PathBuilder::fill();
                        for (i, p) in shape.outline.iter().enumerate() {
                            if i == 0 {
                                path.move_to(to_screen(*p));
                            } else {
                                path.line_to(to_screen(*p));
                            }
                        }
                        path.close();
                        let focused = area.as_deref() == Some(shape.id.as_str());
                        let dim = area.is_some() && !focused;
                        if let Ok(path) = path.build() {
                            window
                                .paint_path(path, rgba(if dim { 0x1c1b2230 } else { 0x1f1e27c0 }));
                        }
                        let mut line = PathBuilder::stroke(px(1.));
                        for (i, p) in shape.outline.iter().enumerate() {
                            if i == 0 {
                                line.move_to(to_screen(*p));
                            } else {
                                line.line_to(to_screen(*p));
                            }
                        }
                        line.close();
                        if let Ok(line) = line.build() {
                            window.paint_path(
                                line,
                                rgba(if focused {
                                    (accent << 8) | 0xc0
                                } else {
                                    0x45434d90
                                }),
                            );
                        }
                    }
                    // Routes: every route faint, the selected place's routes bright.
                    for route in &geometry.routes {
                        let connected =
                            selected.is_some() && (route.from == selected || route.to == selected);
                        if !all_routes && !connected {
                            continue;
                        }
                        let mut line = PathBuilder::stroke(px(if connected { 2.5 } else { 1.2 }));
                        if route.one_way {
                            line = line.dash_array(&[px(5.), px(4.)]);
                        }
                        for (i, p) in route.points.iter().enumerate() {
                            if i == 0 {
                                line.move_to(to_screen(*p));
                            } else {
                                line.line_to(to_screen(*p));
                            }
                        }
                        if let Ok(line) = line.build() {
                            window.paint_path(
                                line,
                                rgba(if connected {
                                    (accent << 8) | 0xff
                                } else {
                                    0x6e768155
                                }),
                            );
                        }
                    }
                    let text_style = window.text_style();
                    // Labels are placed greedily: each tries a few spots and is left
                    // out if every spot would cover a pin or a label already placed.
                    let mut taken: Vec<Bounds<Pixels>> = visible
                        .iter()
                        .map(|index| {
                            let at = to_screen(geometry.places[*index]);
                            let r = px((5. + scale * 0.6).clamp(7., 13.));
                            Bounds::new(point(at.x - r, at.y - r), size(r * 2., r * 2.))
                        })
                        .collect();
                    let mut label = |window: &mut Window,
                                     cx: &mut App,
                                     text: &str,
                                     at: Point<Pixels>,
                                     offsets: &[f32],
                                     color: u32,
                                     size_px: f32,
                                     always: bool| {
                        let run = TextRun {
                            len: text.len(),
                            font: text_style.font(),
                            color: rgb(color).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(
                            SharedString::from(text.to_owned()),
                            px(size_px),
                            &[run],
                            None,
                        );
                        let width = line.width;
                        let height = px(size_px * 1.3);
                        let spot = offsets
                            .iter()
                            .map(|dy| {
                                Bounds::new(
                                    point(at.x - width / 2., at.y + px(*dy)),
                                    size(width, height),
                                )
                            })
                            .find(|b| always || !taken.iter().any(|t| t.intersects(b)));
                        if let Some(spot) = spot {
                            taken.push(spot);
                            let _ =
                                line.paint(spot.origin, height, TextAlign::Left, None, window, cx);
                        }
                    };
                    // Area names when zoomed out enough to need orientation,
                    // larger areas first so they keep their names.
                    if area.is_none() && scale < 6. {
                        let mut shapes: Vec<&AreaShape> = geometry.areas.iter().collect();
                        shapes.sort_by(|a, b| {
                            let extent = |s: &AreaShape| {
                                let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
                                for p in &s.outline {
                                    for i in 0..2 {
                                        lo[i] = lo[i].min(p[i]);
                                        hi[i] = hi[i].max(p[i]);
                                    }
                                }
                                (hi[0] - lo[0]) * (hi[1] - lo[1])
                            };
                            extent(b).total_cmp(&extent(a))
                        });
                        for shape in shapes {
                            let at = to_screen(shape.center);
                            label(
                                window,
                                cx,
                                &shape.name,
                                at,
                                &[-16., -28., -4., -40.],
                                0x8b8794,
                                11.,
                                false,
                            );
                        }
                    }
                    // Pins, drawn so the selected and hovered pins land on top.
                    let mut order: Vec<usize> = (0..visible.len()).collect();
                    order.sort_by_key(|i| {
                        let index = visible[*i];
                        (Some(index) == selected, Some(index) == hovered)
                    });
                    let radius = (5. + scale * 0.6).clamp(7., 13.);
                    for i in order {
                        let index = visible[i];
                        let place = &geometry.pack.places[index];
                        let at = to_screen(geometry.places[index]);
                        if !bounds.dilate(px(20.)).contains(&at) {
                            continue;
                        }
                        let (state, goal) = states[i];
                        let done = is_done(state);
                        let active = Some(index) == selected || Some(index) == hovered;
                        let r = if active { radius + 3. } else { radius };
                        let pin = Bounds::new(
                            point(at.x - px(r), at.y - px(r)),
                            size(px(r * 2.), px(r * 2.)),
                        );
                        let color = tint(place.icon);
                        window.paint_quad(quad(
                            pin,
                            px(r),
                            rgba((color << 8) | if done { 0x40 } else { 0xff }),
                            px(if active || goal { 2. } else { 1. }),
                            rgb(if Some(index) == selected {
                                0xffffff
                            } else if goal {
                                accent
                            } else {
                                0x09090b
                            }),
                            BorderStyle::Solid,
                        ));
                        let glyph = Bounds::new(
                            point(at.x - px(r * 0.6), at.y - px(r * 0.6)),
                            size(px(r * 1.2), px(r * 1.2)),
                        );
                        let _ = window.paint_svg(
                            glyph,
                            SharedString::from(format!("map-icons/{}.svg", icon_name(place.icon))),
                            None,
                            TransformationMatrix::unit(),
                            rgba(if done { 0x09090b90 } else { 0x09090bff }).into(),
                            cx,
                        );
                        if done {
                            let check = Bounds::new(
                                point(at.x + px(r * 0.3), at.y - px(r * 1.1)),
                                size(px(r), px(r)),
                            );
                            window.paint_quad(quad(
                                check,
                                px(r / 2.),
                                rgb(0x5cc98a),
                                px(0.),
                                rgb(0x5cc98a),
                                BorderStyle::Solid,
                            ));
                        }
                        if active || scale > 9. {
                            label(
                                window,
                                cx,
                                &place.name,
                                at,
                                &[r + 2., -(r + 2.) - 16., r + 16.],
                                if active { 0xf4f1f5 } else { 0xb7b3c0 },
                                12.,
                                active,
                            );
                        }
                    }
                    // The walked trail: a thin dotted line of position estimates.
                    if trail.len() > 1 {
                        let mut line = PathBuilder::stroke(px(2.)).dash_array(&[px(2.), px(3.)]);
                        for (i, p) in trail.iter().enumerate() {
                            if i == 0 {
                                line.move_to(to_screen(*p));
                            } else {
                                line.line_to(to_screen(*p));
                            }
                        }
                        if let Ok(line) = line.build() {
                            window.paint_path(line, rgba(0x6cb6ffc0));
                        }
                    }
                    // You are here: a halo, a white dot and a label.
                    if let Some((at, _)) = player {
                        let at = to_screen(at);
                        let halo = 16.;
                        window.paint_quad(quad(
                            Bounds::new(
                                point(at.x - px(halo), at.y - px(halo)),
                                size(px(halo * 2.), px(halo * 2.)),
                            ),
                            px(halo),
                            rgba(0x6cb6ff33),
                            px(0.),
                            rgb(0x6cb6ff),
                            BorderStyle::Solid,
                        ));
                        let r = 7.;
                        window.paint_quad(quad(
                            Bounds::new(
                                point(at.x - px(r), at.y - px(r)),
                                size(px(r * 2.), px(r * 2.)),
                            ),
                            px(r),
                            rgb(0xffffff),
                            px(3.),
                            rgb(0x6cb6ff),
                            BorderStyle::Solid,
                        ));
                        label(window, cx, "You", at, &[-30.], 0xffffff, 12., true);
                    }
                });
            },
        )
        .size_full();
        let hit_geometry = geometry.clone();
        let hit_bounds = bounds_cell.clone();
        let screen_to_world = move |this: &Desktop, position: Point<Pixels>| -> Option<[f32; 2]> {
            let view = this.maps.views.get(veyveytool_core::route::game_id(game))?;
            let bounds = hit_bounds.get();
            let half = point(bounds.size.width / 2., bounds.size.height / 2.);
            Some([
                view.center[0] + f32::from(position.x - bounds.origin.x - half.x) / view.scale,
                view.center[1] - f32::from(position.y - bounds.origin.y - half.y) / view.scale,
            ])
        };
        let pick = {
            let screen_to_world = screen_to_world.clone();
            move |this: &Desktop, position: Point<Pixels>| -> Option<usize> {
                let view = this.maps.views.get(veyveytool_core::route::game_id(game))?;
                let at = screen_to_world(this, position)?;
                let reach = 14. / view.scale.max(0.01);
                hit_visible
                    .iter()
                    .map(|i| {
                        let p = hit_geometry.places[*i];
                        (*i, (p[0] - at[0]).powi(2) + (p[1] - at[1]).powi(2))
                    })
                    .filter(|(_, d)| *d <= reach * reach)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i)
            }
        };
        let zoom_at = {
            let screen_to_world = screen_to_world.clone();
            move |this: &mut Desktop, position: Point<Pixels>, factor: f32| {
                let Some(before) = screen_to_world(this, position) else {
                    return;
                };
                let view = this.map_view(game);
                view.glide = None;
                view.auto = false;
                view.scale = (view.scale * factor).clamp(0.05, 60.);
                let after = screen_to_world(this, position).unwrap_or(before);
                let view = this.map_view(game);
                view.center[0] += before[0] - after[0];
                view.center[1] += before[1] - after[1];
            }
        };
        let zoom_pinch = zoom_at.clone();
        let pick_move = pick.clone();
        div()
            .id(SharedString::from(key))
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(if hovered.is_some() {
                CursorStyle::PointingHand
            } else {
                CursorStyle::Arrow
            })
            .child(canvas)
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(20.));
                if event.modifiers.control || event.modifiers.platform {
                    // Ctrl+wheel, and Windows/X11 touchpad pinches, zoom.
                    zoom_at(this, event.position, (f32::from(delta.y) * 0.004).exp());
                } else {
                    let view = this.map_view(game);
                    view.glide = None;
                    view.auto = false;
                    let scale = view.scale.max(0.01);
                    view.center[0] -= f32::from(delta.x) / scale;
                    view.center[1] += f32::from(delta.y) / scale;
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .on_pinch(cx.listener(move |this, event: &PinchEvent, _, cx| {
                zoom_pinch(this, event.position, 1. + event.delta);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let view = this.map_view(game);
                    view.glide = None;
                    view.drag = Some((event.position, view.center, false));
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if this.canvas_pan.is_some() {
                        return;
                    }
                    let view = this.map_view(game);
                    view.glide = None;
                    view.drag = Some((event.position, view.center, true));
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if this.canvas_pan.is_some() || this.canvas_drag.is_some() {
                    this.map_view(game).drag = None;
                    return;
                }
                let hovered = pick_move(this, event.position);
                let view = this.map_view(game);
                let mut changed = view.hovered != hovered;
                view.hovered = hovered;
                if let Some((start, center, moved)) = &mut view.drag {
                    if !matches!(
                        event.pressed_button,
                        Some(MouseButton::Left | MouseButton::Middle)
                    ) {
                        view.drag = None;
                    } else {
                        let delta = event.position - *start;
                        if !*moved && (f32::from(delta.x).abs() + f32::from(delta.y).abs()) > 4. {
                            *moved = true;
                        }
                        if *moved {
                            view.auto = false;
                            let scale = view.scale.max(0.01);
                            view.center = [
                                center[0] - f32::from(delta.x) / scale,
                                center[1] + f32::from(delta.y) / scale,
                            ];
                            changed = true;
                        }
                    }
                }
                if changed {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(move |this, _: &MouseUpEvent, _, cx| {
                    this.map_view(game).drag = None;
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                    let drag = this.map_view(game).drag.take();
                    if drag.is_some_and(|(_, _, moved)| !moved) {
                        let index = pick(this, event.position);
                        this.map_action(MapAction::Select(game, index, false), window, cx);
                    }
                    cx.notify();
                }),
            )
            .child(
                // Zoom controls float over the canvas like a map app's.
                column()
                    .absolute()
                    .right(px(10.))
                    .bottom(px(10.))
                    .gap_1()
                    .children(player.map(|_| {
                        self.icon_button(
                            format!("map-find-me-{game:?}"),
                            "person",
                            "Center on the player",
                            Action::Map(MapAction::FindMe(game)),
                            true,
                            cx,
                        )
                        .bg(rgb(SURFACE))
                    }))
                    .child(
                        self.icon_button(
                            format!("map-zoom-in-{game:?}"),
                            "add",
                            "Zoom in · pinch or Ctrl+scroll",
                            Action::Map(MapAction::Zoom(game, 1.4)),
                            true,
                            cx,
                        )
                        .bg(rgb(SURFACE)),
                    )
                    .child(
                        self.icon_button(
                            format!("map-zoom-out-{game:?}"),
                            "remove",
                            "Zoom out",
                            Action::Map(MapAction::Zoom(game, 1. / 1.4)),
                            true,
                            cx,
                        )
                        .bg(rgb(SURFACE)),
                    )
                    .child(
                        self.icon_button(
                            format!("map-fit-{game:?}"),
                            "target",
                            "Fit to view",
                            Action::Map(MapAction::Fit(game)),
                            true,
                            cx,
                        )
                        .bg(rgb(SURFACE)),
                    ),
            )
            .child(
                row()
                    .absolute()
                    .left(px(10.))
                    .bottom(px(10.))
                    .px_2()
                    .py_1()
                    .gap_2()
                    .rounded_md()
                    .bg(rgba((SURFACE << 8) | 0xd0))
                    .text_size(px(12.))
                    .text_color(rgb(MUTED))
                    .child(if shown == 0 {
                        self.no_matches(context, Field::Filter, cx)
                    } else {
                        label(format!("{shown} shown")).into_any_element()
                    })
                    .children(player.map(|(_, near)| {
                        row()
                            .gap_1()
                            .child(div().size(px(6.)).rounded_full().bg(rgb(0x6cb6ff)))
                            .child(format!("Near {}", geometry.pack.places[near].name))
                    }))
                    .children(
                        self.snapshot
                            .map
                            .as_ref()
                            .filter(|m| m.game == geometry.game)
                            .map(|_| {
                                row()
                                    .gap_1()
                                    .child(div().size(px(6.)).rounded_full().bg(rgb(0x5cc98a)))
                                    .child("Live progress")
                            }),
                    ),
            )
            .into_any_element()
    }

    /// Map toolbar controls shown in the Practice toolbar for the Map feature.
    pub(super) fn map_toolbar(&mut self, game: Game, cx: &mut Context<Self>) -> Div {
        #[cfg(feature = "viewer3d")]
        if self.map_view(game).view_3d {
            return self.map3d_toolbar(game, cx);
        }
        let Some(geometry) = self.geometry(game) else {
            return row();
        };
        let desktop = cx.entity();
        let view = self
            .maps
            .views
            .entry(veyveytool_core::route::game_id(game))
            .or_default();
        let hidden = view.hidden.clone();
        let marks = view.marks;
        let area = view.area.clone();
        let all_routes = view.all_routes;
        let present: Vec<MarkerIcon> = MarkerIcon::ALL
            .into_iter()
            .filter(|i| geometry.pack.places.iter().any(|p| p.icon == *i))
            .collect();
        let shown = present
            .iter()
            .filter(|i| !hidden.contains(icon_name(**i)))
            .count();
        let edition = geometry.game;
        let categories = {
            let desktop = desktop.clone();
            let present = present.clone();
            let hidden = hidden.clone();
            Button::new("map-categories")
                .small()
                .ghost()
                .label(if shown == present.len() {
                    "All categories".to_string()
                } else {
                    format!("{shown} of {} categories", present.len())
                })
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    menu = menu.item(Desktop::menu_action(
                        &desktop,
                        "Show all",
                        Action::Map(MapAction::ShowAll(game)),
                    ));
                    menu = menu.separator();
                    for icon in &present {
                        let name = icon_name(*icon);
                        menu = menu.item(
                            Desktop::menu_action(
                                &desktop,
                                icon_label(*icon, edition),
                                Action::Map(MapAction::Category(game, name)),
                            )
                            .checked(!hidden.contains(name)),
                        );
                    }
                    menu = menu.separator();
                    for icon in &present {
                        menu = menu.item(Desktop::menu_action(
                            &desktop,
                            format!("Only {}", icon_label(*icon, edition).to_lowercase()),
                            Action::Map(MapAction::Only(game, icon_name(*icon))),
                        ));
                    }
                    menu.min_w(px(220.))
                })
        };
        let mut area_names: Vec<(String, String)> = geometry
            .areas
            .iter()
            .map(|a| (a.id.clone(), a.name.clone()))
            .collect();
        area_names.sort_by(|a, b| a.1.cmp(&b.1));
        area_names.dedup_by(|a, b| a.0 == b.0);
        let area_label = area
            .as_ref()
            .and_then(|id| area_names.iter().find(|(a, _)| a == id))
            .map_or("Whole world".to_string(), |(_, n)| n.clone());
        let areas = {
            let desktop = desktop.clone();
            Button::new("map-area")
                .small()
                .ghost()
                .label(area_label)
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    menu = menu.item(
                        Desktop::menu_action(
                            &desktop,
                            "Whole world",
                            Action::Map(MapAction::Area(game, None)),
                        )
                        .checked(area.is_none()),
                    );
                    menu = menu.separator();
                    for (id, name) in &area_names {
                        menu = menu.item(
                            Desktop::menu_action(
                                &desktop,
                                name.clone(),
                                Action::Map(MapAction::Area(game, Some(id.clone()))),
                            )
                            .checked(area.as_ref() == Some(id)),
                        );
                    }
                    menu.max_h(px(420.)).min_w(px(220.))
                })
        };
        let mut segments = row().gap_1();
        for option in Marks::ALL {
            segments = segments.child(
                self.button(
                    format!("map-marks-{option:?}"),
                    option.label(),
                    Action::Map(MapAction::Marks(game, option)),
                    true,
                    cx,
                )
                .small()
                .ghost()
                .selected(marks == option),
            );
        }
        let instances: Vec<(u64, String)> = self
            .maps
            .instances
            .for_game(edition)
            .map(|i| (i.id, i.label()))
            .collect();
        let active = self
            .maps
            .instances
            .active(edition)
            .map(|i| (i.id, i.name.clone()));
        let instance_menu = {
            let desktop = desktop.clone();
            let active_id = active.as_ref().map(|a| a.0);
            Button::new("map-instance")
                .small()
                .ghost()
                .icon(icon("dashboard").size(px(14.)))
                .label(active.map_or("Default".to_string(), |a| a.1))
                .tooltip("Map instance: marks, goals and notes for a run or category")
                .dropdown_caret(true)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                    for (id, label) in &instances {
                        menu = menu.item(
                            Desktop::menu_action(
                                &desktop,
                                label.clone(),
                                Action::Map(MapAction::Instance(game, *id)),
                            )
                            .checked(Some(*id) == active_id),
                        );
                    }
                    if !instances.is_empty() {
                        menu = menu.separator();
                    }
                    menu = menu.item(
                        Desktop::menu_action(
                            &desktop,
                            "New instance for a run…",
                            Action::Map(MapAction::NewInstance(game)),
                        )
                        .icon(icon("add")),
                    );
                    if let Some(id) = active_id {
                        menu = menu
                            .item(Desktop::menu_action(
                                &desktop,
                                "Run, category and tags…",
                                Action::EditScope(ScopeTarget::MapInstance(id)),
                            ))
                            .item(Desktop::menu_action(
                                &desktop,
                                "Delete this instance",
                                Action::Map(MapAction::DeleteInstance(id)),
                            ));
                    }
                    menu.min_w(px(240.))
                })
        };
        let bar = row().gap_2().flex_wrap();
        #[cfg(feature = "viewer3d")]
        let bar = bar.when(super::map3d::game_to_title(game).is_some(), |r| {
            r.child(
                row()
                    .gap_1()
                    .child(
                        Button::new("map-toggle-2d-active")
                            .small()
                            .ghost()
                            .selected(true)
                            .label("2D"),
                    )
                    .child(
                        self.button(
                            "map-toggle-3d",
                            "3D",
                            Action::Map3d(super::map3d::Map3dAction::Toggle3d(game)),
                            true,
                            cx,
                        )
                        .small()
                        .ghost(),
                    ),
            )
        });
        bar.child(self.icon_button(
            "map-find",
            "search",
            "Find a place · Link places in notes with [[Name]]",
            Action::Map(MapAction::Find(game)),
            true,
            cx,
        ))
        .child(categories)
        .child(areas)
        .child(segments)
        .child(
            self.button(
                "map-routes",
                "Routes",
                Action::Map(MapAction::Routes(game)),
                true,
                cx,
            )
            .small()
            .ghost()
            .selected(all_routes)
            .tooltip("Show every route, or only the selected place's"),
        )
        .child({
            let desktop = desktop.clone();
            Button::new("map-trail")
                .small()
                .ghost()
                .label("Trail")
                .selected(
                    self.maps
                        .views
                        .get(veyveytool_core::route::game_id(game))
                        .is_some_and(|v| v.show_trail),
                )
                .tooltip("Show where you walked this session")
                .dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    menu.item(Desktop::menu_action(
                        &desktop,
                        "Show or hide trail",
                        Action::Map(MapAction::Trail(game)),
                    ))
                    .item(Desktop::menu_action(
                        &desktop,
                        "Clear trail",
                        Action::Map(MapAction::ClearTrail(game)),
                    ))
                })
        })
        .child(instance_menu)
    }

    /// The location pane body: the selected place, or an overview.
    pub(super) fn map_detail(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let game = context.game;
        let Some(geometry) = self.geometry(game) else {
            return muted("This map could not be loaded.").into_any_element();
        };
        let selected = self.map_view(game).selected;
        #[cfg(feature = "viewer3d")]
        let sel_3d = self.maps.map3d.selected.clone();
        let body = {
            #[cfg(feature = "viewer3d")]
            if let Some(sel) = sel_3d.as_ref() {
                self.map3d_selection_detail(game, sel, window, cx)
            } else {
                match selected.filter(|i| *i < geometry.pack.places.len()) {
                    Some(index) => self.place_detail(game, &geometry, index, window, cx),
                    None => self.map_overview(game, &geometry, cx),
                }
            }
            #[cfg(not(feature = "viewer3d"))]
            match selected.filter(|i| *i < geometry.pack.places.len()) {
                Some(index) => self.place_detail(game, &geometry, index, window, cx),
                None => self.map_overview(game, &geometry, cx),
            }
        };
        div()
            .id(SharedString::from(format!("map-detail-{game:?}")))
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(body)
            .into_any_element()
    }

    fn map_overview(
        &mut self,
        game: Game,
        geometry: &Geometry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let edition = geometry.game;
        let instance = self
            .maps
            .instances
            .active(edition)
            .map(|i| i.label())
            .unwrap_or_else(|| "Default".into());
        let count = |kind: &str| {
            geometry
                .pack
                .places
                .iter()
                .filter(|p| p.kind == kind)
                .count()
        };
        let done = |this: &Self, kind: &str| {
            (0..geometry.pack.places.len())
                .filter(|i| {
                    geometry.pack.places[*i].kind == kind && is_done(this.effective(geometry, *i))
                })
                .count()
        };
        let mut list = column().gap_3().p_3();
        list = list.child(
            column()
                .gap_1()
                .child(label(instance).font_weight(FontWeight::SEMIBOLD))
                .child(muted(
                    if self
                        .snapshot
                        .map
                        .as_ref()
                        .is_some_and(|m| m.game == edition)
                    {
                        "Reading kills and lit checkpoints from the game"
                    } else if self.snapshot.connection.is_some() {
                        "Attached; waiting for the player to load"
                    } else {
                        "Not attached"
                    },
                )),
        );
        let mut stats = column().gap_1();
        for (kind, icon_kind, name) in [
            ("boss", MarkerIcon::Boss, "Bosses killed"),
            (
                "bonfire",
                MarkerIcon::for_place(edition, "bonfire"),
                match edition {
                    GameEdition::Bloodborne => "Lamps lit",
                    GameEdition::EldenRing => "Graces found",
                    _ => "Bonfires lit",
                },
            ),
            ("item", MarkerIcon::Item, "Items collected"),
        ] {
            let total = count(kind);
            if total == 0 {
                continue;
            }
            stats = stats.child(
                row()
                    .h(px(32.))
                    .gap_2()
                    .child(marker(icon_kind, 16.))
                    .child(label(name).flex_1())
                    .child(muted(format!("{} / {total}", done(self, kind)))),
            );
        }
        list = list.child(stats);
        // Notes whose place a map update removed: kept, listed, removable.
        if let Some(active) = self.maps.instances.active(edition).map(|i| i.id) {
            let unplaced = self.maps.instances.unplaced(active, &geometry.targets);
            if !unplaced.is_empty() {
                let notes = &self
                    .maps
                    .instances
                    .entries
                    .iter()
                    .find(|i| i.id == active)
                    .map(|i| i.notes.clone())
                    .unwrap_or_default();
                let mut section = column().gap_1().child(card_title("Not on the map"));
                for index in unplaced {
                    let note = &notes[index];
                    let name = if note.label.is_empty() {
                        "Unknown place".to_string()
                    } else {
                        note.label.clone()
                    };
                    let detail = if note.note.trim().is_empty() {
                        match (note.goal, note.manual) {
                            (true, _) => "Goal".to_string(),
                            (_, Some(_)) => "Marked".to_string(),
                            _ => String::new(),
                        }
                    } else {
                        note.note.lines().next().unwrap_or_default().to_string()
                    };
                    section = section.child(
                        row()
                            .gap_2()
                            .min_h(px(32.))
                            .child(
                                column()
                                    .flex_1()
                                    .child(label(name).truncate())
                                    .when(!detail.is_empty(), |c| {
                                        c.child(muted(detail).truncate())
                                    }),
                            )
                            .child(
                                self.icon_button(
                                    format!("unplaced-{active}-{index}"),
                                    "close",
                                    "Remove this note (its place is no longer on the map)",
                                    Action::Map(MapAction::RemoveNote(active, index)),
                                    true,
                                    cx,
                                )
                                .small(),
                            ),
                    );
                }
                list = list.child(section);
            }
        }
        // Location-referenced notes pinned to native map coordinates.
        if let Some(active) = self.maps.instances.active(edition) {
            let loc_notes: Vec<(String, [f64; 3], String, String)> = active
                .notes
                .iter()
                .filter_map(|n| {
                    let AnnotationTarget::Position { position } = &n.target else {
                        return None;
                    };
                    let title = if n.label.is_empty() {
                        format!(
                            "{} ({:.1}, {:.1}, {:.1})",
                            position.space_id,
                            position.coordinates[0],
                            position.coordinates[1],
                            position.coordinates[2]
                        )
                    } else {
                        n.label.clone()
                    };
                    let preview = n.note.lines().next().unwrap_or_default().to_string();
                    Some((
                        position.space_id.clone(),
                        position.coordinates,
                        title,
                        preview,
                    ))
                })
                .collect();
            if !loc_notes.is_empty() {
                let mut section = column().gap_1().child(card_title("Location notes"));
                for (i, (map_id, coords, title, preview)) in loc_notes.into_iter().enumerate() {
                    let subtitle = if preview.is_empty() {
                        format!(
                            "{map_id} · {:.1}, {:.1}, {:.1}",
                            coords[0], coords[1], coords[2]
                        )
                    } else {
                        format!("{map_id} · {preview}")
                    };
                    #[cfg(feature = "viewer3d")]
                    let open_action = Action::Map3d(super::map3d::Map3dAction::OpenAt(
                        game,
                        map_id.clone(),
                        [coords[0] as f32, coords[1] as f32, coords[2] as f32],
                        Some(super::map3d::Map3dSelection::Note {
                            map_id: map_id.clone(),
                            coordinates: coords,
                            label: title.clone(),
                        }),
                    ));
                    #[cfg(feature = "viewer3d")]
                    let warp_target = super::map3d::parse_map_id_bytes(&map_id)
                        .and_then(|bytes| maps::warp::point_for_map(edition, bytes, coords, 0.0));
                    #[cfg(not(feature = "viewer3d"))]
                    let warp_target: Option<WarpTarget> = None;
                    let attached_here =
                        self.snapshot.connection.is_some() && self.snapshot.game == Some(game);
                    let row_item = row()
                        .gap_1()
                        .items_center()
                        .child({
                            #[cfg(feature = "viewer3d")]
                            {
                                self.button(
                                    format!("loc-note-{game:?}-{i}"),
                                    "",
                                    open_action,
                                    true,
                                    cx,
                                )
                                .ghost()
                                .small()
                                .flex_1()
                                .child(
                                    column()
                                        .w_full()
                                        .min_w_0()
                                        .child(label(title).truncate())
                                        .child(muted(subtitle).truncate()),
                                )
                            }
                            #[cfg(not(feature = "viewer3d"))]
                            {
                                column()
                                    .flex_1()
                                    .min_w_0()
                                    .child(label(title).truncate())
                                    .child(muted(subtitle).truncate())
                            }
                        })
                        .children(warp_target.map(|target| {
                            self.icon_button(
                                format!("loc-note-warp-{game:?}-{i}"),
                                "travel",
                                "Warp to this location",
                                Action::Map(MapAction::WarpTarget(game, target)),
                                attached_here && self.ready(),
                                cx,
                            )
                            .small()
                        }));
                    section = section.child(row_item);
                }
                list = list.child(section);
            }
        }
        let goals: Vec<usize> = (0..geometry.pack.places.len())
            .filter(|i| self.manual(geometry, *i).1)
            .collect();
        if !goals.is_empty() {
            let mut goal_list = column().gap_1().child(card_title("Goals"));
            for index in goals {
                let place = &geometry.pack.places[index];
                let finished = is_done(self.effective(geometry, index));
                goal_list = goal_list.child(
                    Button::new(SharedString::from(format!("goal-{game:?}-{index}")))
                        .ghost()
                        .small()
                        .w_full()
                        .justify_start()
                        .child(
                            row().w_full().gap_2().child(marker(place.icon, 14.)).child(
                                label(place.name.clone())
                                    .when(finished, |s| s.line_through().text_color(rgb(MUTED))),
                            ),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.map_action(MapAction::Select(game, Some(index), true), window, cx)
                        })),
                );
            }
            list = list.child(goal_list);
        }
        list.into_any_element()
    }

    fn place_detail(
        &mut self,
        game: Game,
        geometry: &Rc<Geometry>,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let place = &geometry.pack.places[index];
        let edition = geometry.game;
        let area = geometry
            .areas
            .iter()
            .find(|a| a.id == place.area_id)
            .map_or(place.area_id.clone(), |a| a.name.clone());
        let (manual, goal) = self.manual(geometry, index);
        let observed = self.observed(geometry, index).cloned();
        let done = done_state(&place.kind);
        let attached_here = self.snapshot.connection.is_some() && self.snapshot.game == Some(game);
        let mut body = column().gap_3().p_3();
        body = body.child(
            row().gap_2().child(marker(place.icon, 22.)).child(
                column()
                    .min_w_0()
                    .child(
                        label(place.name.clone())
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate(),
                    )
                    .child(muted(format!("{} · {area}", place.kind))),
            ),
        );
        // Progress: automatic evidence and the manual mark stay separate.
        let automatic = match &observed {
            Some(ObservationState::Known { state }) => state_label(*state).to_string(),
            Some(ObservationState::Unknown { reason }) if reason.contains("No verified") => {
                "Not tracked for this game yet".into()
            }
            Some(ObservationState::Unknown { .. }) => "Unknown (read failed)".into(),
            None if place.warp.is_some() && attached_here => "Waiting for the game".into(),
            None if place.warp.is_some() => "Attach to read".into(),
            None => "Not tracked".into(),
        };
        let marked = manual == Some(done);
        body = body.child(
            column()
                .gap_1()
                .child(
                    row()
                        .h(px(ROW_HEIGHT))
                        .gap_2()
                        .child(label("From the game").flex_1())
                        .child(muted(automatic)),
                )
                .child(
                    row()
                        .h(px(ROW_HEIGHT))
                        .gap_2()
                        .child(label(done_label(&place.kind)).flex_1())
                        .child(
                            Switch::new(SharedString::from(format!("map-mark-{game:?}-{index}")))
                                .accessibility_label(format!("Mark {}", done_label(&place.kind)))
                                .checked(marked)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.map_action(
                                        MapAction::Mark(game, index, (!marked).then_some(done)),
                                        window,
                                        cx,
                                    )
                                })),
                        ),
                )
                .child(
                    row()
                        .h(px(ROW_HEIGHT))
                        .gap_2()
                        .child(label("Goal").flex_1())
                        .child(
                            Switch::new(SharedString::from(format!("map-goal-{game:?}-{index}")))
                                .accessibility_label("Goal")
                                .checked(goal)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.map_action(MapAction::Goal(game, index), window, cx)
                                })),
                        ),
                ),
        );
        let warp = geometry.warp(index).is_some();
        #[cfg(feature = "viewer3d")]
        if let Some((_, dest)) = geometry.anchors.iter().find(|(i, _)| *i == index)
            && let (Some(map_bytes), Some(coords)) = (dest.map, dest.coordinates)
        {
            let map_id = super::map3d::format_map_id(map_bytes);
            let p = [coords[0] as f32, coords[1] as f32, coords[2] as f32];
            let in_3d = self.map_view(game).view_3d;
            body = body.child(
                row()
                    .h(px(ROW_HEIGHT))
                    .gap_2()
                    .items_center()
                    .child(
                        muted(format!(
                            "{map_id} · {:.1}, {:.1}, {:.1}",
                            coords[0], coords[1], coords[2]
                        ))
                        .flex_1()
                        .truncate(),
                    )
                    .child(
                        self.button(
                            format!("map-open-3d-{game:?}-{index}"),
                            if in_3d { "Focus 3D" } else { "View in 3D" },
                            Action::Map3d(super::map3d::Map3dAction::OpenAt(game, map_id, p, None)),
                            true,
                            cx,
                        )
                        .small()
                        .ghost(),
                    ),
            );
        }
        if warp || place.kind == "boss" {
            let ready = warp && attached_here && self.ready();
            body = body.child(
                self.button(
                    format!("map-warp-{game:?}-{index}"),
                    "Warp here",
                    Action::Map(MapAction::Warp(game, index)),
                    ready,
                    cx,
                )
                .primary()
                .icon(icon("travel"))
                .w_full()
                .tooltip(if !warp {
                    "Travel has no warp to this boss"
                } else if ready {
                    "Uses the travel warp for this location"
                } else {
                    "Attach to the game to warp"
                }),
            );
        }
        // Notes for this place in the active instance, with [[links]].
        if let Some(target) = Self::annotation(geometry, index) {
            let instance_id = self.maps.instances.active_mut(edition).id;
            // Aliases of one destination share a note, so they share an editor.
            let key = format!("{instance_id}|{target:?}");
            if !self.maps.notes.contains_key(&key) {
                let text = self
                    .maps
                    .instances
                    .active(edition)
                    .and_then(|i| i.note(&target))
                    .map(|n| n.note.clone())
                    .unwrap_or_default();
                let state = cx.new(|cx| {
                    let mut state = gpui::component::input::TextareaState::new(window, cx)
                        .placeholder("Notes for this place. Link others with [[Name]].");
                    state.set_value(text, window, cx);
                    state
                });
                let note_target = target.clone();
                let subscription =
                    cx.subscribe_in(&state, window, move |this, state, event, _, cx| {
                        if let InputEvent::Change = event {
                            let value = state.read(cx).value().to_string();
                            this.maps
                                .instances
                                .active_mut(edition)
                                .edit(&note_target, |n| n.note = value);
                            this.schedule_instances_save(cx);
                            this.refresh_note_tokens(state, &[edition], cx);
                        }
                    });
                self.refresh_note_tokens(&state, &[edition], cx);
                self.maps.notes.insert(
                    key.clone(),
                    NotesEntry {
                        state,
                        _subscription: subscription,
                    },
                );
            }
            let state = self.maps.notes[&key].state.clone();
            body = body.child(
                column()
                    .gap_1()
                    .child(
                        row()
                            .child(card_title("Notes").flex_1())
                            .child(self.icon_button(
                                format!("map-link-{game:?}-{index}"),
                                "add",
                                "Insert a [[link]] to a place or item",
                                Action::PickLink(LinkTarget::Place(game, index)),
                                true,
                                cx,
                            )),
                    )
                    .child(self.note_editor(&state, cx).h(px(120.))),
            );
        }
        // Connected places, in route direction.
        let mut connected = column().gap_1();
        let mut any = false;
        for route in &geometry.routes {
            let (other, arrow) = if route.from == Some(index) {
                (route.to, "→")
            } else if route.to == Some(index) {
                (route.from, if route.one_way { "←" } else { "→" })
            } else {
                continue;
            };
            let Some(other) = other else { continue };
            any = true;
            let target = &geometry.pack.places[other];
            connected = connected.child(
                Button::new(SharedString::from(format!(
                    "map-route-{game:?}-{index}-{other}"
                )))
                .ghost()
                .small()
                .w_full()
                .justify_start()
                .child(
                    row()
                        .w_full()
                        .gap_2()
                        .child(muted(arrow))
                        .child(marker(target.icon, 14.))
                        .child(label(target.name.clone()).truncate())
                        .when(route.one_way, |s| s.child(muted("one-way"))),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.map_action(MapAction::Select(game, Some(other), true), window, cx)
                })),
            );
        }
        if any {
            body = body.child(
                column()
                    .gap_1()
                    .child(card_title("Connected"))
                    .child(connected),
            );
        }
        let backlinks = self.backlinks(geometry, index);
        if !backlinks.is_empty() {
            let mut list = column().gap_1().child(card_title("Mentioned in"));
            for (i, (text, action)) in backlinks.into_iter().enumerate() {
                list = list.child(
                    self.button(
                        format!("map-backlink-{game:?}-{index}-{i}"),
                        "",
                        action,
                        true,
                        cx,
                    )
                    .ghost()
                    .small()
                    .w_full()
                    .child(
                        row()
                            .w_full()
                            .gap_2()
                            .child(icon("events").size(px(14.)))
                            .child(label(text).truncate()),
                    ),
                );
            }
            body = body.child(list);
        }
        body.into_any_element()
    }

    /// A notes text area whose `[[links]]` render as clickable chips.
    pub(super) fn note_editor(
        &self,
        state: &Entity<gpui::component::input::TextareaState>,
        cx: &Context<Self>,
    ) -> gpui::component::input::Textarea {
        let desktop = cx.entity().downgrade();
        gpui::component::input::Textarea::new(state)
            .token(|token, _, _| {
                let id = token.token().id().to_string();
                let icon = link_icon(&id);
                gpui::component::input::InputToken::new(token)
                    .icon(gpui::component::Icon::default().path(format!("map-icons/{icon}.svg")))
                    .text_color(rgb(0xf0c27a))
            })
            .on_token_click(move |event, window, cx| {
                let id = event.token().id().to_string();
                if let Some(desktop) = desktop.upgrade() {
                    desktop.update(cx, |this, cx| this.open_link(&id, window, cx));
                }
            })
    }

    /// Fuzzy picker of places and items that inserts a `[[link]]`.
    pub(super) fn pick_link(
        &mut self,
        target: LinkTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let games = match target {
            LinkTarget::Place(game, _) => vec![GameEdition::from(game)],
            LinkTarget::Workspace(id) => self
                .custom
                .get(id)
                .map(|w| scope_games(&w.scope(), self.context().game))
                .unwrap_or_default(),
        };
        let multi = games.len() > 1;
        let items = links::catalog(&games)
            .into_iter()
            .map(|t| {
                let prefix = if multi {
                    format!("{}: ", veyveytool_core::custom::game_label(t.game()))
                } else {
                    String::new()
                };
                PickItem {
                    title: t.name().to_owned(),
                    detail: match &t {
                        links::Target::Place { kind, .. } => kind.clone(),
                        links::Target::Item { .. } => "item".into(),
                    },
                    action: Action::InsertLink(target, format!("[[{prefix}{}]]", t.name())),
                    game: Some(t.game()),
                }
            })
            .collect();
        self.open_picker(items, "Link a place or item…", window, cx);
    }

    pub(super) fn insert_link(
        &mut self,
        target: LinkTarget,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = match target {
            LinkTarget::Workspace(id) => self.notes.get(&id).map(|n| n.state.clone()),
            LinkTarget::Place(game, index) => {
                let edition = GameEdition::from(game);
                let instance = self.maps.instances.active_mut(edition).id;
                self.geometry(game)
                    .and_then(|g| Self::annotation(&g, index))
                    .and_then(|target| self.maps.notes.get(&format!("{instance}|{target:?}")))
                    .map(|n| n.state.clone())
            }
        };
        if let Some(state) = state {
            state.update(cx, |state, cx| {
                let value = state.value().to_string();
                let joined = if value.is_empty() || value.ends_with(char::is_whitespace) {
                    format!("{value}{text} ")
                } else {
                    format!("{value} {text} ")
                };
                state.set_value(joined, window, cx);
            });
            // set_value does not emit Change; store and tokenize explicitly.
            let value = state.read(cx).value().to_string();
            match target {
                LinkTarget::Workspace(id) => {
                    if let Some(workspace) = self.custom.get_mut(id) {
                        workspace.notes = value;
                    }
                    self.schedule_custom_save(cx);
                    let games = self
                        .custom
                        .get(id)
                        .map(|w| scope_games(&w.scope(), self.context().game))
                        .unwrap_or_default();
                    self.refresh_note_tokens(&state, &games, cx);
                }
                LinkTarget::Place(game, index) => {
                    if let Some(geometry) = self.geometry(game)
                        && let Some(annotation) = Self::annotation(&geometry, index)
                    {
                        self.maps
                            .instances
                            .active_mut(geometry.game)
                            .edit(&annotation, |n| n.note = value);
                        self.schedule_instances_save(cx);
                        self.refresh_note_tokens(&state, &[geometry.game], cx);
                    }
                }
            }
            state.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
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
