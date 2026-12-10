# Map data

The data behind the desktop's Map tab. The serialized contracts are in
`crates/core/src/maps.rs`; `catalog.json` lists generated packs and hashes.
`map-preview.html` explores all five games with the real data outside the app.
Category icons, filters, manual marks, goals, notes per map instance and
attachment-scoped automatic observation are implemented; marks and notes are
stored in `data.sqlite`. Each note remembers its place's name, so when a pack
update gives a place a new id the note follows it (by unique name within the
game); notes whose place is gone are kept and listed under "Not on the map".
The Elden Ring overlay remains future work.

## Sources checked on 2026-12-01

| Supported game | MapGenie directory | DS Map snapshot | Local placements |
| --- | --- | --- | --- |
| Dark Souls Remastered | Not listed | 29 areas, 249 places, 265 routes | 18 MSBs, 11,572 parts |
| Dark Souls II: Scholar | Not listed | 42 areas, 135 places, 121 routes | 28 MSBs, 26,624 parts |
| Dark Souls III | Not listed | 23 areas, 427 places, 288 routes | Not extracted |
| Bloodborne | Not listed | 16 areas, 235 places, 262 routes | Not extracted |
| Elden Ring | Lands Between and Realm of Shadow | 49 areas, 147 places, 135 routes | Not extracted |

`destinations.json` adds Gubtool's travel catalog for every supported game at the
pinned backend revision. It contains 991 targets, including 327 native coordinate
records. DS3 has 103 targets with 25 coordinate records; Bloodborne has 66 targets
with 22 coordinate records. These are backend catalog coordinates, not extracted
terrain meshes or verified collision surfaces. The remaining targets are named
bonfire, lamp, grace or location transitions without explicit XYZ.

388 schematic pins have a unique case-insensitive match to a destination of the
same kind. Their `warp` link uses the native catalog action; schematic coordinates
are never passed to that action. Unmatched and ambiguous names retain no warp
link. Backend identifiers are scoped to the pinned revision and use native IDs,
coordinate bits and original resource identifiers where numeric IDs are shared.
DS3's source lists Keep Ruins and Abyss Watchers with the same checkpoint ID;
both source records are retained and distinguished. Labels and encounter
prerequisites still require runtime review.

[MapGenie](https://mapgenie.io/elden-ring) exposes 5,709 locations for the Lands
Between and 1,869 for Realm of Shadow in the unauthenticated pages inspected.
Those are observed page counts, not a completeness guarantee. Its directory also
lists Nightreign, which this app does not support. `sources/mapgenie.json` records
the map IDs, tile templates, zoom ranges and icon atlas metadata. Its footer
requires permission to reproduce content; marker payloads and image tiles are
not copied into these packs.

[DS Map](https://dsmap.link/) supplies the five snapshots in `sources/dsmap`.
The deployed module URLs are retained. The [About page](https://dsmap.link/about/)
describes hand-entered schematic layouts, not exact terrain or scale. DSR includes
Artorias of the Abyss; DS2 uses Scholar with the Crowns DLCs; DS3 includes both
DLCs; Bloodborne includes The Old Hunters and excludes Chalice Dungeons. The
deployed app also exposes the captured Elden Ring module, although its About
page does not document that dataset. No reuse license was found on the inspected
pages. Treat the captured content as research data; its presence here does not
grant redistribution rights.

[Fextralife Maps](https://darksouls.wiki.fextralife.com/Maps) supplies references
to 13 DS1 map image file pages, with 11 thumbnail URLs observed. These include
area maps and a world map. `sources/fextralife.json` preserves the titles, file
pages, thumbnail dimensions and license link. The page explicitly requires
permission to reproduce the maps, so the images are referenced rather than
bundled. These raster maps have no verified game-coordinate calibration.

[Smithbox](https://github.com/vawser/Smithbox) reads native game data and includes
map, parameter, text and event editors. Its map editor is useful for independent
spot checks and for tracing entity IDs through EMEVD, item lots and generator
params. Its current distribution is Windows only and its code is GPL-3.0-or-later.
No Smithbox code or binaries were copied. The native exporter was checked against
the separate [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) reader.

## Regeneration

From the repository root, using the recorded snapshots only:

```nu
mise run maps:gather
```

To read local DSR files and extract just the DS2 MSBs using the `map-placements`
bookmark of `~/coding/nuxe`:

```nu
mise run maps:gather -- --nuxe /home/veya/coding/nuxe/build/linux/x86_64/release/nuxe --ds1 '/mnt/data/SteamLibrary/steamapps/common/DARK SOULS REMASTERED' --ds2 '/mnt/data/SteamLibrary/steamapps/common/Dark Souls II Scholar of the First Sin/Game'
```

Either game path can be omitted. `--ds1` takes the game root; `--ds2` takes its
`Game` directory. `--data-root PATH` chooses another snapshot/output directory.
The gatherer needs `sha256sum` and `date`; it adds no crate dependencies. Game
inputs are read only, temporary extracted binaries use an automatically removed
directory, and only JSON metadata is retained. The output contains no meshes,
textures, encryption keys, executables or saves. A failure reports the failing
command; completed prior captures remain available.

DSR PC already ships loose `map/MapStudio/*.msb` files; no DS1 archive unpacker
is needed for this installation. The `m99_*` development maps are excluded. DS2
uses nuxe's existing RSA/AES extraction, matching the standard
`/map/mAA_BB_00_00/mAA_BB_00_00.msb` path hashes in `GameDataEbl`. Other map suffixes
are not searched. Each record retains the MSB SHA-256, source path, part offset,
original name, type, model index, transforms and available entity ID. DS2 also
retains the archive bucket and file index. Snapshots are split by game/map so they
can be inspected and loaded independently.

Browser captures are deliberate snapshots, not a background crawler. To refresh
DS Map, inspect the current app's module URLs in the T3 browser and serialize each
module's default export as
`{ "url": "deployed-module-url", "observed_on": "YYYY-MM-DD", "map": ... }` into
the matching `sources/dsmap/<game>.json`. Preserve names, source IDs, tags and
original coordinates. Update the snapshot's observation date and this document,
then regenerate. Refresh the restricted asset manifests separately.

## Format and links

`MapPack` schema version 1 separates sources, coordinate spaces, visual layers,
places and routes. Every place/layer/route retains a source record. Game editions
are explicit; original DS2 and Scholar cannot share a pack silently. Native packs
are per map, while each DS Map topology pack spans its game's schematic areas.

Coordinates belong to a named space. Native map-local XYZ uses Y up; schematic
XYZ uses arbitrary units; raster XY uses top-left pixels; web-map coordinates use
longitude/latitude. DS Map area spaces retain their translation into its
schematic world. Route bend points stay in that world; region-offset endpoints
stay in their area space. Missing route endpoints are rejected rather than
guessed. Floors are optional and scoped to their area's space. Raw snapshots
retain the source's additional styling, labels, descriptions and geometry.

The normalized schematic geometry contains outlines and feature polylines. It
does not recreate DS Map's entire rendering or building meshes. Native parts are
placements, not terrain: a collision part's origin is not its navigable surface.
File placement accuracy means the transform was decoded, not that a named item
or enemy was identified in gameplay. No calibration between web/raster/schematic
and native spaces has been established. Raw imported coordinates are not
automatically treated as landing points.

Use `(pack_id, place_id)` as a persistent `PlaceRef`. DS Map place IDs retain the
source IDs. Native IDs use map ID, original part name and duplicate occurrence;
their meaning is tied to the recorded source build. Never use a translated label,
UI row index or file byte offset as a long-term place identity. Migration across
game revisions needs an explicit identity review. A verified alias table can
later link a named schematic place to native parts. The catalog matches above
are named actions, not spatial calibration.

Entity, event-flag, item-lot and catalog bindings are distinct types. Native
DS1 entity bindings and supported catalog `automatic` bindings are populated.
Native character parts include NPCs as well as
enemies. An entity ID is not a death flag, and an item
lot is not a unique world pickup. DS2 enemy generators and item/event parameters
still need extraction. Sources can disagree or use approximate placements; retain
the competing evidence until checked instead of merging by name or proximity.

## Markers, filtering and connected records

Every place and catalog destination has a shared `MarkerIcon`. Souls checkpoints
use a bonfire, Bloodborne uses a lamp, and Elden Ring uses a grace symbol. Other
icons distinguish bosses, enemies, NPCs, items, doors, secrets, covenants,
landmarks, native geometry and map connections. The 13 SVG assets in
`assets/map-icons` are original filled glyphs sized for map pins. They work
offline and are category symbols, not game artwork.

The preview starts with the checkpoint category selected. Use **Category** for
Bonfires/Lamps/Graces, Items, Bosses or the other categories; **Marks** filters
unmarked, completed or goal records, and **Find** searches names. These filters
apply to both visible icons and the Location list. Connected route buttons
navigate to the same linked records and preserve route direction. The selected
location's routes can be highlighted independently of the other routes.

Manual killed/collected/unlocked marks and the goal toggle are independent.
Names linked to the same catalog destination share notes and manual marks
across schematic and native-coordinate views. `MapPack::annotation_target`
supplies this canonical identity for future persistence; unlinked locations
keep their `PlaceRef`. Automatic evidence remains a separate record. The
preview's notes and marks are session-local and have no game-memory connection.

## Automatic observations

`maps::tracking` implements read-only observations from the backend's existing
verified catalog bindings: DS2 boss death flags and bonfire lighting, Bloodborne
boss death flags, and Elden Ring boss death flags and grace unlocks. Failed reads
and missing bindings produce an explicit unknown state. The reader deliberately
avoids backend boolean helpers that turn failed reads into an alive result.

The consumer subscribes only the visible linked records:

```rust
client.send(service::Request::WatchMap(maps::tracking::WatchRequest {
    game: pack.game,
    expected_pid: attached_pid,
    watches: pack.tracking_watches(visible_place_ids)?,
}))?;
```

The worker checks the attached game and PID, deduplicates reads by destination,
and regularly refreshes every 500 ms for at most 256 visible records. Results
are exposed as `service::Snapshot::map`, with game, PID and observation time.
Observations clear during loading or on detach, process loss, game changes and
reattachment. They are attachment-scoped; no save identity is claimed.

Individual pickup flags, ordinary enemy respawn semantics, Bloodborne lamp
activation, and DSR/DS3 completion mappings still need verified data/readers.
Inventory quantities cannot identify a particular world pickup. Unknown values
must not be treated as alive, uncollected or complete. Manual overrides can be
displayed through `ObservationState::effective` while preserving the original
automatic state. Automatic reads do not write flags or mark a manual goal done.

The live observation path is implemented but has not been exercised against
running games here. The HTML preview reports its offline state explicitly; the
native desktop Maps renderer and its subscriptions are not connected yet.

## Spatial and warp primitives

`maps::spatial` provides points, polylines, polygons, indexed triangle meshes,
bounds, floor-scoped surfaces, normalized rays, nearest-surface intersection,
affine transforms and inverse calibration. Mesh indices, bounds and finite
coordinates are validated. Landing surfaces must be explicitly authored as
triangulated surfaces; a native object origin does not imply a walkable surface.
`Calibration::apply` rejects unverified or wrong-space transforms.

`PlanView` maps pixels to XZ with an explicit Y. `NativePlanView` also carries the
native map/checkpoint frame; `Destination::point_at` rejects a view from another
frame. Thus an arbitrary 2D click does not invent an elevation or map identity.
DS2 carries a quaternion; the other backends use yaw in radians.

`maps::warp::destinations(game)` supplies the named targets without touching game
memory. `WarpTarget` is either a catalog destination or a native point anchored
to a coordinate-bearing destination. The pure `warp::validate` function rejects
unknown IDs, mismatched frames, non-finite/out-of-range coordinates and wrong or
invalid orientations. No library row index is serialized.

The desktop consumer can create a point and queue it on the existing worker:

```rust
let target = destination.point_at(&native_view, pixel, elevation)?;
client.send(service::Request::MapWarp(maps::warp::WarpRequest {
    game: destination.game,
    expected_pid: attached_pid,
    target,
}))?;
```

The worker checks the selected game, attached PID and loaded player before
executing. Named warps reuse existing travel actions. Point warps reuse the
backend's coordinate warp implementation and the chosen anchor's transition
context: DS3 retains DLC checks, DS2 retains the Flexile ship behavior, and
Elden Ring retains DLC checks and the anchor's night setting. A point warp does
not implement a boss's conditional approach or quest prerequisites. It does not
mark a boss dead, pick up an item or complete a route. Hook/loading behavior and
new point warps have not been tested against running games in this session.

The interactive preview opens on Bloodborne and includes DS3 and the other three
games. It shows sourced schematic outlines/routes and a separate native-coordinate
view with an explicit height. Native views show destination points, not terrain.
Click a pin or choose it from the keyboard-accessible location list; stage a
named target or click the native view to stage a point. The output is a target
draft; the live caller adds the current PID. Preview notes and goal/collected/
killed marks are session-local and have no game-memory connection.

## Future save/run and UI integration

`TrackingScope` reserves save identity, character identity, NG cycle and optional
run identity. A copied save's path is not a reliable identity. Static packs must
remain immutable when a run changes. `Annotation` reserves notes, manual marks,
free-position pins and goals linked to `PlaceRef`. Automatic `TrackingSnapshot`
observations remain separate from manual annotations. No persistence is wired.

`tracking_snapshot` is an explicit unavailable stub until saves and runs exist.
It must not return an empty success that looks like everything is alive or
uncollected. A future implementation needs timestamped, scoped observations and
unknown state on detach, load or stale data. Respawning enemies, permanent boss
flags, inventory counts and one-time pickups have different semantics. Verify
bindings per edition/build and treat absence of evidence as unknown.

The next UI change can add a Maps tab, select game/pack/floor, and render the
offline layers and linked place details. Notes, checklist entries and goals can
navigate to the same `PlaceRef`. Once save/run identities exist, selecting one
should filter annotations and observations by that exact scope. Read live player
position and verified flags through the existing serialized Gubtool service
worker. Map rendering must not create another game attachment. Player/map-space
alignment and cross-map transforms need runtime checks before showing a live pin.
The Elden Ring HUD overlay remains deferred.

## Verification

`verification.json` records a comparison against SoulsFormats commit `9c0da6b0`:
all 38,196 part counts, names, types, positions, rotations, scales and DS1 entity
IDs matched across the 46 native maps. That checks the file data, not live
positions or progression. The generator validates schema version, duplicate IDs,
source/space/route references, coordinate-space cycles and finite coordinates
for every pack before writing it. `catalog.json` records each pack's SHA-256.

`mise run test:core -- --test maps` checks all real catalog identities and point
formats, Bloodborne native clicks, attachment rejection, projection, stacked-floor
ray hits, affine inversion, marker language, subscription validation, unknown
read failures and shared annotation/observation identities. Core lint passes.
The HTML preview was inspected
at desktop and mobile widths; its real DOM interactions were exercised for
all five games: named targets, explicit-height clicks, staged requests, notes
and goal marks, checkpoint/item category icons, search/state/category filters,
cross-view marks and connected-route navigation. This does not substitute for
live game-memory verification.
