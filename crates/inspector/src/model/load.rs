//! Loading a model: its FLVER and texture packs, wherever else its textures
//! live, and its animations.
use super::{AnimFile, Model, TextureQuality, animation_id};
use crate::catalog::base_model;
use crate::{Catalog, Source, Title};
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;
use veyveytool_formats::bnd::{self, BinderFile};
use veyveytool_havok::{Compendium, Skeleton};
use veyveytool_morpheme::Network;
use veyveytool_viewport::{Flver, Mesh, Rig};

impl Catalog {
    /// Elden Ring's material definitions (`allmaterial*.matbinbnd.dcx`): matbin base
    /// name -> albedo texture base name. Read once in parallel with zero-copy binder views.
    pub fn matbins(&self) -> &std::collections::HashMap<String, String> {
        use rayon::prelude::*;
        self.matbins.get_or_init(|| {
            let paths = [
                "/material/allmaterial.matbinbnd.dcx",
                "/material/allmaterial_dlc01.matbinbnd.dcx",
                "/material/allmaterial_dlc02.matbinbnd.dcx",
            ];
            let batches: Vec<Vec<(String, String)>> = paths
                .par_iter()
                .filter_map(|p| {
                    let raw = self.source().read(p).ok()?;
                    let mut pairs = Vec::new();
                    let _ = bnd::with_entries(&raw, |entries| {
                        pairs.reserve(entries.len());
                        for e in entries {
                            if !e.ends_with_ascii_ci(b".matbin") {
                                continue;
                            }
                            let Ok(bytes) = e.data_cow() else { continue };
                            if let Some(albedo) = veyveytool_textures::matbin_albedo(&bytes) {
                                let name = e.name();
                                let base = name
                                    .rsplit(['\\', '/'])
                                    .next()
                                    .unwrap_or(&name)
                                    .to_lowercase();
                                if let Some(stem) = base.strip_suffix(".matbin") {
                                    pairs.push((stem.to_owned(), albedo));
                                }
                            }
                        }
                        Ok(())
                    });
                    Some(pairs)
                })
                .collect();
            let total: usize = batches.iter().map(Vec::len).sum();
            let mut out = std::collections::HashMap::with_capacity(total);
            for batch in batches {
                for (k, v) in batch {
                    out.insert(k, v);
                }
            }
            out
        })
    }
}

impl Catalog {
    /// Load the model of `c{chr}` with its skeleton and animation index.
    pub fn model(&self, chr: u32) -> Result<Model> {
        self.model_with_quality(chr, TextureQuality::default())
    }

    /// Load a model with a separate cap for decoded texture mips.
    pub fn model_with_quality(&self, chr: u32, quality: TextureQuality) -> Result<Model> {
        self.read_model(chr, Some(quality))
    }

    /// Load a model without its textures, to work out where it is and not to
    /// draw it.
    pub fn bare_model(&self, chr: u32) -> Result<Model> {
        self.read_model(chr, None)
    }

    fn read_model(&self, chr: u32, quality: Option<TextureQuality>) -> Result<Model> {
        let src = self.source();
        let name = format!("c{chr:04}");
        let source = model_path(self.title, &name);
        let raw = src
            .read(&source)
            .with_context(|| format!("read {source}"))?;
        // Threads of their own: what is only read once must not be waited for
        // in rayon's pool, which reads it.
        let (mesh, (clips, clip_notes), hints, params) = std::thread::scope(|threads| {
            let clips = threads.spawn(|| {
                let mut notes = Vec::new();
                let clips = if self.title == Title::DarkSouls2Scholar {
                    Clips::morpheme(src, &name, &mut notes)
                } else {
                    Clips::havok(src, chr, &mut notes)
                };
                (clips, notes)
            });
            let hints = (quality.is_some() && self.title == Title::EldenRing)
                .then(|| threads.spawn(|| self.matbins()));
            let params = threads.spawn(|| self.params());
            let mesh = match quality {
                Some(_) => self.mesh_and_textures(chr, &name, &raw),
                None => read_model_binder(src, &name, &raw)
                    .map(|(flver, _)| (flver, Vec::new(), Vec::new())),
            };
            (mesh, joined(clips), hints.map(joined), joined(params))
        });
        let (flver, packs, mut notes) = mesh?;
        let mut textures = Textures::new(chr);
        for pack in &packs {
            match veyveytool_textures::tpf_slices(pack) {
                Ok(list) => list
                    .into_iter()
                    .for_each(|(name, dds)| textures.add(&name, dds)),
                Err(e) => notes.push(format!("Textures: {e:#}")),
            }
        }
        let mut dds = textures.dds;
        let missing = missing_object_textures(&flver.meshes, &dds);
        let borrowed = match quality.is_none() || missing.is_empty() {
            true => Vec::new(),
            false => map_textures(src, &missing),
        };
        for (n, bytes) in &borrowed {
            dds.entry(n.clone()).or_insert(bytes);
        }

        notes.extend(clip_notes);
        let mut rig = Rig::new(flver, clips.skeleton);
        static NO_HINTS: OnceLock<HashMap<String, String>> = OnceLock::new();
        let hints = hints.unwrap_or_else(|| NO_HINTS.get_or_init(HashMap::new));
        if let Some(quality) = quality
            && rig.attach_textures_with(&dds, &name, quality.max_size(), hints) == 0
            && !dds.is_empty()
        {
            notes.push("No textures matched the model's materials.".into());
        }
        let params = params.map(|p| {
            let variation = p.behavior_variation(chr);
            (p, variation)
        });
        if params.is_none() && self.title != Title::DarkSouls2Scholar {
            notes.push("Attack params could not be read; hitboxes are unavailable.".into());
        }
        let default_masks = params
            .as_ref()
            .and_then(|(p, _)| p.draw_mask(chr))
            .filter(|masks| rig.shows(masks))
            .unwrap_or_else(|| rig.default_masks());
        Ok(Model {
            default_masks,
            params,
            rig,
            source,
            files: clips.files,
            compendiums: clips.compendiums,
            morpheme: clips.morpheme,
            notes,
        })
    }

    /// The mesh in a model binder, every texture pack for it and what went
    /// wrong.
    fn mesh_and_textures(
        &self,
        chr: u32,
        name: &str,
        raw: &[u8],
    ) -> Result<(Flver, Vec<Vec<u8>>, Vec<String>)> {
        let src = self.source();
        // The first texture binder there is.
        let own = || {
            let binders = texture_binders(self.title, chr);
            let path = binders.iter().find(|p| src.exists(p))?;
            Some(read_packs(src, path))
        };
        let (model, own) = rayon::join(|| read_model_binder(src, name, raw), own);
        let (flver, mut packs) = model?;
        for other in borrowed_models(&flver.meshes, name) {
            packs.extend(borrowed_packs(src, &other));
        }
        let mut notes = Vec::new();
        match own {
            Some(Ok(own)) => packs.extend(own),
            Some(Err(e)) => notes.push(format!("Textures: {e:#}")),
            None => {}
        }
        Ok((flver, packs, notes))
    }
}

/// What a thread returned, or its panic.
fn joined<T>(thread: std::thread::ScopedJoinHandle<'_, T>) -> T {
    thread
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

fn model_path(title: Title, name: &str) -> String {
    if title == Title::DarkSouls2Scholar {
        format!("/model/chr/{name}.bnd")
    } else {
        format!("/chr/{name}.chrbnd.dcx")
    }
}

/// Where a model's textures may be besides its own binder, best first.
fn texture_binders(title: Title, chr: u32) -> Vec<String> {
    if title == Title::DarkSouls2Scholar {
        return vec![format!("/model/chr/c{chr:04}.texbnd")];
    }
    // Variants (c2031) often use their base model's (c2030) textures.
    let base = base_model(chr);
    std::iter::once(chr)
        .chain(base)
        .flat_map(|chr| ["", "_h", "_l"].map(|size| format!("/chr/c{chr:04}{size}.texbnd.dcx")))
        .collect()
}

fn read_binder(src: &dyn Source, path: &str) -> Result<Vec<BinderFile>> {
    bnd::read(&src.read(path)?)
}

fn is_tpf(name: &str) -> bool {
    name.to_lowercase().contains(".tpf")
}

/// The texture packs in a binder.
fn read_packs(src: &dyn Source, path: &str) -> Result<Vec<Vec<u8>>> {
    bnd::with_entries(&src.read(path)?, |entries| {
        entries
            .iter()
            .filter(|e| is_tpf(&e.name()))
            .map(|e| e.data_vec())
            .collect()
    })
}

/// The FLVER in a model binder, and its texture packs: in the binder, or in
/// DS1's split `.chrtpfbhd`/`.chrtpfbdt`.
fn read_model_binder(src: &dyn Source, name: &str, raw: &[u8]) -> Result<(Flver, Vec<Vec<u8>>)> {
    bnd::with_entries(raw, |entries| {
        let mut flver = None;
        let mut packs = Vec::new();
        let mut split_header: Option<Vec<u8>> = None;
        for e in entries {
            if flver.is_none() && (e.ends_with_ascii_ci(b".flver") || e.ends_with_ascii_ci(b".flv"))
            {
                let data = e.data_cow()?;
                if Flver::is(&data) {
                    flver = Some(Flver::parse(&data)?);
                    continue;
                }
            }
            if e.ends_with_ascii_ci(b".chrtpfbhd") {
                split_header = Some(e.data_vec()?);
            } else if is_tpf(&e.name()) {
                packs.push(e.data_vec()?);
            }
        }
        if let Some(header) = split_header
            && let Ok(body) = src.read(&format!("/chr/{name}.chrtpfbdt"))
        {
            let _ = bnd::with_split_entries(&header, &body, |split| {
                for e in split {
                    if is_tpf(&e.name())
                        && let Ok(bytes) = e.data_vec()
                    {
                        packs.push(bytes);
                    }
                }
                Ok(())
            });
        }
        let flver = flver.context("no FLVER in the model binder")?;
        Ok((flver, packs))
    })
}

/// Other models whose textures `meshes` use (DSR's Asylum Demon uses
/// c2239's), by their paths.
fn borrowed_models(meshes: &[Mesh], name: &str) -> Vec<String> {
    let mut borrowed: Vec<String> = Vec::new();
    for (_, path) in meshes.iter().flat_map(|m| &m.textures) {
        let lower = path.to_lowercase().replace('\\', "/");
        let Some(rest) = lower.split("/chr/").nth(1) else {
            continue;
        };
        let other = rest.split('/').next().unwrap_or("");
        if other.len() == 5
            && other.starts_with('c')
            && other != name
            && !borrowed.iter().any(|b| b == other)
        {
            borrowed.push(other.to_owned());
        }
    }
    borrowed
}

fn borrowed_packs(src: &dyn Source, other: &str) -> Vec<Vec<u8>> {
    let mut packs = Vec::new();
    if let Ok(files) = read_binder(src, &format!("/chr/{other}.chrbnd.dcx")) {
        packs.extend(texture_packs(src, other, &files));
    }
    // Texture-only models (DS3's c5019 for the Nameless King).
    let binder = ["", "_h", "_l"]
        .iter()
        .find_map(|size| read_packs(src, &format!("/chr/{other}{size}.texbnd.dcx")).ok());
    packs.extend(binder.into_iter().flatten());
    packs
}

/// A model's textures by the lowercase names its materials use.
struct Textures<'a> {
    /// (name, base model's name) of a variant.
    variant: Option<(String, String)>,
    dds: HashMap<String, &'a [u8]>,
}

impl<'a> Textures<'a> {
    fn new(chr: u32) -> Self {
        Self {
            variant: base_model(chr).map(|base| (format!("c{chr:04}"), format!("c{base:04}"))),
            dds: HashMap::new(),
        }
    }

    /// Adds a texture unless its name is taken. Low-detail ones (`_l`) answer
    /// to the plain name, a base model's also to the variant's name.
    fn add(&mut self, name: &str, dds: &'a [u8]) {
        let name = name.to_lowercase();
        let name = name.strip_suffix("_l").unwrap_or(&name);
        if let Some((variant, base)) = &self.variant
            && let Some(rest) = name.strip_prefix(base.as_str())
        {
            self.dds.entry(format!("{variant}{rest}")).or_insert(dds);
        }
        self.dds.entry(name.to_owned()).or_insert(dds);
    }
}

/// Albedos named after a map object (DS3's Ancient Wyvern uses
/// `o302595_c3140_a`) that aren't in `dds`: they live in the maps' split
/// texture archives. Sorted.
fn missing_object_textures(meshes: &[Mesh], dds: &HashMap<String, &[u8]>) -> Vec<String> {
    meshes
        .iter()
        .filter_map(|m| {
            let (_, path) = m.textures.iter().find(|(k, _)| {
                let k = k.to_lowercase();
                k.contains("diffuse") || k.contains("albedo")
            })?;
            let base = path
                .rsplit(['\\', '/'])
                .next()?
                .split('.')
                .next()?
                .to_lowercase();
            (base.starts_with('o') && !dds.contains_key(&base)).then_some(base)
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// TPFs of a model: in its binder, and DS1's split `.chrtpfbhd`/`.chrtpfbdt`.
fn texture_packs(src: &dyn Source, model: &str, files: &[BinderFile]) -> Vec<Vec<u8>> {
    let mut packs: Vec<Vec<u8>> = files
        .iter()
        .filter(|f| f.name.to_lowercase().contains(".tpf"))
        .map(|f| f.data.clone())
        .collect();
    if let Some(header) = files
        .iter()
        .find(|f| f.name.to_lowercase().ends_with(".chrtpfbhd"))
        && let Ok(body) = src.read(&format!("/chr/{model}.chrtpfbdt"))
        && let Ok(split) = bnd::read_split(&header.data, &body)
    {
        packs.extend(
            split
                .into_iter()
                .filter(|f| f.name.to_lowercase().contains(".tpf"))
                .map(|f| f.data),
        );
    }
    packs
}

/// Textures named in `wanted` from the maps' split archives
/// (`/map/mNN/mNN_000N.tpfbhd` + `.tpfbdt`): headers are searched by name
/// first, so only archives that have them are read.
fn map_textures(src: &dyn Source, wanted: &[String]) -> Vec<(String, Vec<u8>)> {
    let utf16 = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let needles: Vec<Vec<u8>> = wanted.iter().map(|w| utf16(w)).collect();
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for header_path in src
        .list("/map/")
        .into_iter()
        .filter(|p| p.ends_with(".tpfbhd"))
    {
        if out.len() >= wanted.len() {
            break;
        }
        let Ok(header) = src.read(&header_path) else {
            continue;
        };
        let lower: Vec<u8> = header.iter().map(u8::to_ascii_lowercase).collect();
        if !needles
            .iter()
            .any(|n| memchr::memmem::find(&lower, n).is_some())
        {
            continue;
        }
        let body_path = header_path.replace(".tpfbhd", ".tpfbdt");
        let Ok(body) = src.read(&body_path) else {
            continue;
        };
        let _ = bnd::with_split_entries(&header, &body, |entries| {
            for e in entries {
                let entry = e.name().to_lowercase();
                if !wanted.iter().any(|w| entry.contains(w.as_str())) {
                    continue;
                }
                let Ok(data) = e.data_cow() else { continue };
                if let Ok(list) = veyveytool_textures::tpf(&data) {
                    for (n, bytes) in list {
                        let n = n.to_lowercase();
                        if wanted.contains(&n) && !out.iter().any(|(k, _)| *k == n) {
                            out.push((n, bytes));
                        }
                    }
                }
            }
            Ok(())
        });
    }
    out
}

/// A model's animations and what they play on.
#[derive(Default)]
struct Clips {
    skeleton: Option<Skeleton>,
    files: BTreeMap<u64, AnimFile>,
    compendiums: Vec<Compendium>,
    morpheme: Option<Network>,
}

impl Clips {
    /// Dark Souls II's.
    fn morpheme(src: &dyn Source, name: &str, notes: &mut Vec<String>) -> Self {
        let mut clips = Self::default();
        let path = format!("/morpheme4/chr/{name}.anibnd.dcx");
        let entries = match read_binder(src, &path) {
            Ok(entries) => entries,
            Err(e) => {
                notes.push(format!("{path}: {e:#}"));
                return clips;
            }
        };
        match entries
            .iter()
            .find(|f| f.name.to_lowercase().ends_with(".nmb"))
        {
            Some(nmb) => match veyveytool_morpheme::network(&nmb.data) {
                Ok(net) => {
                    clips.skeleton = Some(net.skeleton.clone());
                    clips.morpheme = Some(net);
                }
                Err(e) => notes.push(format!("Morpheme rig: {e:#}")),
            },
            None => notes.push(format!("{path} has no morpheme network.")),
        }
        for f in entries {
            if let Some((id, _)) = veyveytool_morpheme::clip_id(&f.name) {
                clips.files.entry(id).or_insert(AnimFile {
                    data: f.data,
                    compendium: None,
                });
            }
        }
        clips
    }

    fn havok(src: &dyn Source, chr: u32, notes: &mut Vec<String>) -> Self {
        let mut clips = Self::from_binders(Self::binders(src, chr), notes);
        // A variant plays its base model's animations where it has none.
        if let Some(base) = base_model(chr) {
            let base = Self::from_binders(Self::binders(src, base), &mut Vec::new());
            clips.fill_from(base);
        }
        clips
    }

    /// The binder of a model and the ones with animations the game loads
    /// when it needs them (`c3530_c3530`, `c2130_div00`).
    fn binders(src: &dyn Source, chr: u32) -> Vec<Result<AniBinder>> {
        let name = format!("c{chr:04}");
        let mut paths = vec![format!("/chr/{name}.anibnd.dcx")];
        paths.extend(
            src.list(&format!("/chr/{name}_"))
                .into_iter()
                .filter(|p| p.ends_with(".anibnd.dcx")),
        );
        paths.retain(|p| src.exists(p));
        paths
            .into_par_iter()
            .map(|path| {
                src.read(&path)
                    .and_then(|raw| AniBinder::read(&raw))
                    .map_err(|e| anyhow::anyhow!("{path}: {e:#}"))
            })
            .collect()
    }

    fn fill_from(&mut self, base: Self) {
        let before = self.compendiums.len();
        self.compendiums.extend(base.compendiums);
        for (id, mut file) in base.files {
            file.compendium = file.compendium.map(|index| index + before);
            self.files.entry(id).or_insert(file);
        }
    }

    /// The first binder with an animation keeps it, the last skeleton counts.
    fn from_binders(binders: Vec<Result<AniBinder>>, notes: &mut Vec<String>) -> Self {
        let mut clips = Self::default();
        let mut skeleton = None;
        for binder in binders {
            let binder = match binder {
                Ok(binder) => binder,
                Err(e) => {
                    notes.push(e.to_string());
                    continue;
                }
            };
            let compendium = binder.compendium.map(|c| {
                clips.compendiums.push(c);
                clips.compendiums.len() - 1
            });
            if let Some(data) = binder.skeleton {
                skeleton = Some((data, compendium));
            }
            for (id, data) in binder.animations {
                clips
                    .files
                    .entry(id)
                    .or_insert(AnimFile { data, compendium });
            }
        }
        if let Some((data, compendium)) = skeleton {
            let compendium = compendium
                .and_then(|c| clips.compendiums.get(c))
                .or_else(|| clips.compendiums.first());
            match veyveytool_havok::parse_with_compendium(&data, compendium) {
                Ok(h) => clips.skeleton = h.skeleton,
                Err(e) => notes.push(format!("Skeleton: {e:#}")),
            }
        }
        if clips.skeleton.is_none() {
            notes.push("No Havok skeleton found; animations cannot play.".into());
        }
        clips
    }
}

/// The Havok files of one `.anibnd`.
#[derive(Default)]
struct AniBinder {
    compendium: Option<Compendium>,
    skeleton: Option<Vec<u8>>,
    animations: Vec<(u64, Vec<u8>)>,
}

impl AniBinder {
    fn read(raw: &[u8]) -> Result<Self> {
        bnd::with_entries(raw, |entries| {
            let mut out = Self::default();
            for e in entries {
                if e.ends_with_ascii_ci(b".compendium") {
                    if let Ok(data) = e.data_cow()
                        && let Ok(c) = veyveytool_havok::parse_compendium(&data)
                    {
                        out.compendium = Some(c);
                    }
                } else if e.ends_with_ascii_ci(b"skeleton.hkx") {
                    if let Ok(data) = e.data_vec() {
                        out.skeleton = Some(data);
                    }
                } else if e.ends_with_ascii_ci(b".hkx")
                    && let Some(id) = animation_id(&e.name())
                    && let Ok(data) = e.data_vec()
                {
                    out.animations.push((id, data));
                }
            }
            Ok(out)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AniBinder, Clips, Textures, borrowed_models, missing_object_textures, model_path,
        texture_binders,
    };
    use crate::Title;
    use std::collections::HashMap;
    use veyveytool_viewport::Mesh;

    fn mesh(textures: &[(&str, &str)]) -> Mesh {
        Mesh {
            textures: textures
                .iter()
                .map(|(kind, path)| (kind.to_string(), path.to_string()))
                .collect(),
            ..Mesh::default()
        }
    }

    #[test]
    fn a_variant_falls_back_to_its_base_models_textures() {
        let ds3 = Title::DarkSouls3;
        assert_eq!(model_path(ds3, "c2031"), "/chr/c2031.chrbnd.dcx");
        let binders = texture_binders(ds3, 2031);
        assert_eq!(binders[0], "/chr/c2031.texbnd.dcx");
        assert_eq!(binders[2], "/chr/c2031_l.texbnd.dcx");
        assert_eq!(
            binders[3..5],
            ["/chr/c2030.texbnd.dcx", "/chr/c2030_h.texbnd.dcx"]
        );
        assert_eq!(texture_binders(ds3, 2030).len(), 3);
        // DS2 numbers its models without that scheme.
        let ds2 = texture_binders(Title::DarkSouls2Scholar, 1031);
        assert_eq!(ds2, ["/model/chr/c1031.texbnd"]);
    }

    #[test]
    fn borrowed_models_are_named_by_their_texture_paths() {
        let meshes = [
            mesh(&[
                ("g_Diffuse", r"N:\FRPG\data\Model\chr\C2239\tex\body.tga"),
                ("g_Bump", r"N:\FRPG\data\Model\chr\c2230\tex\n.tga"),
            ]),
            mesh(&[
                ("g_Diffuse", "N:/x/chr/c2239/again.tga"),
                ("g_Diffuse", "N:/x/chr/common/c1.tga"),
                ("g_Diffuse", "N:/x/obj/o1000/tex.tga"),
                ("g_Diffuse", "N:/x/chr/c5019/tex.tga"),
            ]),
        ];
        assert_eq!(borrowed_models(&meshes, "c2230"), ["c2239", "c5019"]);
    }

    #[test]
    fn textures_answer_to_plain_and_variant_names() {
        let mut textures = Textures::new(2031);
        textures.add("C2031_Body_a", &[1]);
        textures.add("c2030_body_a", &[2]);
        textures.add("c2030_cloth_a_L", &[3]);
        textures.add("c2030_cloth_a", &[4]);
        let mut names: Vec<_> = (textures.dds.into_iter())
            .map(|(name, dds)| (name, dds.to_vec()))
            .collect();
        names.sort();
        let expected = [
            ("c2030_body_a", 2),
            ("c2030_cloth_a", 3),
            // Its own texture wins over the base model's.
            ("c2031_body_a", 1),
            ("c2031_cloth_a", 3),
        ];
        assert_eq!(names, expected.map(|(n, b)| (n.to_owned(), vec![b])));
        let mut base = Textures::new(2030);
        base.add("c2030_body_a", &[1]);
        assert_eq!(base.dds.len(), 1);
    }

    #[test]
    fn only_object_albedos_that_are_missing_are_looked_up() {
        let meshes = [
            mesh(&[("g_DiffuseTexture", r"N:\obj\O302595_c3140_a.tif")]),
            mesh(&[("g_Albedo", "x/o100_a.tif")]),
            mesh(&[("g_Albedo", "x/o302595_c3140_a.tga")]),
            mesh(&[("g_Bumpmap", "x/o200_n.tif")]),
            mesh(&[("g_Albedo", "x/c3140_a.tif")]),
            mesh(&[]),
        ];
        let have = HashMap::from([("o100_a".to_owned(), &[][..])]);
        assert_eq!(missing_object_textures(&meshes, &have), ["o302595_c3140_a"]);
    }

    #[test]
    fn unreadable_binders_are_noted_and_the_rest_still_loads() {
        let animations = |list: &[(u64, u8)]| AniBinder {
            animations: list.iter().map(|&(id, b)| (id, vec![b])).collect(),
            ..AniBinder::default()
        };
        let binders = vec![
            Ok(animations(&[(3000, 1), (3001, 1)])),
            Err(anyhow::anyhow!("/chr/c1_div01.anibnd.dcx: truncated")),
            Ok(AniBinder {
                skeleton: Some(b"not havok".to_vec()),
                ..animations(&[(3001, 2), (3002, 2)])
            }),
        ];
        let mut notes = Vec::new();
        let clips = Clips::from_binders(binders, &mut notes);
        let files: Vec<_> = clips.files.iter().map(|(id, f)| (*id, f.data[0])).collect();
        assert_eq!(files, [(3000, 1), (3001, 1), (3002, 2)]);
        assert_eq!(notes[0], "/chr/c1_div01.anibnd.dcx: truncated");
        assert!(notes[1].starts_with("Skeleton: "), "{}", notes[1]);
        assert_eq!(notes[2], "No Havok skeleton found; animations cannot play.");
    }
}
