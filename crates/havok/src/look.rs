//! How a character's behaviour file (`.behbnd`) lets it turn towards what it looks at.
use crate::tagfile::{Compendium, Obj, Tagfile};
use std::collections::{HashMap, HashSet};

/// Bones that follow each other and share a turn, a `CustomLookAtTwistModifierTwistParam`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LookChain {
    /// Bones of the skeleton, or -1.
    pub first: i16,
    pub last: i16,
    /// How much of the whole angle they turn.
    pub share: f32,
    /// How much of what is left they turn in a frame: once they are there, until then,
    /// and on the way back.
    pub gains: [f32; 3],
}

/// Turns some bones towards the target, a `CustomLookAtTwistModifier`. Angles are in
/// degrees.
#[derive(Clone, Debug, PartialEq)]
pub struct LookAt {
    /// What the events of animations switch it on by.
    pub id: i32,
    /// Whether it turns to the side before it turns up.
    pub is_sideways_first: bool,
    /// Up, down, right and left.
    pub most: [f32; 4],
    pub least: [f32; 4],
    /// How far from straight ahead it notices the target.
    pub senses: f32,
    pub chains: Vec<LookChain>,
}

/// The numbers a character sets for its behaviour, by name.
type Properties = HashMap<String, u32>;

/// What turns a character, from the files of its behaviour binder. Leaves out what is
/// switched off for good.
pub fn look_ats<'a>(
    files: impl IntoIterator<Item = &'a [u8]>,
    compendium: Option<&Compendium>,
) -> Vec<LookAt> {
    let files = files.into_iter();
    let files = files.filter_map(|file| Tagfile::parse_with_compendium(file, compendium).ok());
    let files: Vec<Tagfile> = files.collect();
    let properties: Properties = files.iter().filter_map(properties).flatten().collect();
    let looks = files.iter().flat_map(|file| in_file(file, &properties));
    looks.collect()
}

fn properties(file: &Tagfile) -> Option<Properties> {
    let names = strings(
        file,
        file.first_object("hkbCharacterStringData")?,
        "characterPropertyNames",
    );
    let data = file.first_object("hkbCharacterData")?;
    let values = file.ptr(data, "characterPropertyValues")?;
    let values = file.array(values, "wordVariableValues")?;
    let values = file.u32s_at(values.pos, values.count);
    Some(names.into_iter().zip(values).collect())
}

fn strings(file: &Tagfile, object: Obj, name: &str) -> Vec<String> {
    let strings = file.elements(object, name);
    let strings = strings.map(|one| file.string_at(one.pos).unwrap_or_default());
    strings.collect()
}

fn in_file(file: &Tagfile, properties: &Properties) -> Vec<LookAt> {
    let Some(names) = file.first_object("hkbBehaviorGraphStringData") else {
        return Vec::new();
    };
    let names = strings(file, names, "characterPropertyNames");
    // The members of an object that take their value from a property of the character.
    let bound = |object: Obj| -> Properties {
        const TO_CHARACTER: u8 = 1;
        let Some(set) = file.ptr(object, "variableBindingSet") else {
            return Properties::new();
        };
        let bindings = file.elements(set, "bindings").filter_map(|binding| {
            let kind = file.field(binding, "bindingType")?.1;
            if file.bytes(kind, 1)? != [TO_CHARACTER] {
                return None;
            }
            let name = names.get(file.u32(binding, "variableIndex")? as usize)?;
            let member = file.string(binding, "memberPath")?;
            Some((member, *properties.get(name)?))
        });
        bindings.collect()
    };
    let off = switched_off(file, &bound);
    let looks = file.objects("CustomLookAtTwistModifier");
    let looks = looks.filter(|look| !off.contains(&look.pos));
    let looks = looks.filter_map(|look| look_at(file, look, &bound(look)));
    looks.collect()
}

/// The modifiers in lists that the character has switched off, by their positions.
fn switched_off(file: &Tagfile, bound: &impl Fn(Obj) -> Properties) -> HashSet<usize> {
    const LIST: &str = "hkbModifierList";
    let is_off = |list: &Obj| (bound(*list).get("enable")).is_some_and(|value| value & 0xFF == 0);
    let mut lists: Vec<Obj> = file.objects(LIST).filter(is_off).collect();
    let mut off = HashSet::new();
    while let Some(list) = lists.pop() {
        for modifier in file.pointers(list, "modifiers") {
            if off.insert(modifier.pos) && file.is_a(modifier.ty, LIST) {
                lists.push(modifier);
            }
        }
    }
    off
}

fn look_at(file: &Tagfile, look: Obj, bound: &Properties) -> Option<LookAt> {
    let number = |name: &str| match bound.get(name) {
        Some(value) => Some(f32::from_bits(*value)),
        None => file.f32(look, name),
    };
    let sides = |names: [&str; 4]| -> Option<[f32; 4]> {
        let [up, down, right, left] = names.map(number);
        Some([up?, down?, right?, left?])
    };
    let chains = file.elements(look, "twistParam").enumerate();
    let chains = chains.map(|(nth, chain)| {
        let bound = |name: &str| bound.get(&format!("twistParam:{nth}/{name}"));
        let number = |name: &str| match bound(name) {
            Some(value) => Some(f32::from_bits(*value)),
            None => file.f32(chain, name),
        };
        let bone = |name: &str| match bound(name) {
            Some(value) => Some(*value as i16),
            None => file.i16(chain, name),
        };
        Some(LookChain {
            first: bone("startBoneIndex")?,
            last: bone("endBoneIndex")?,
            share: number("targetRotationRate")?,
            gains: [
                number("newTargetGain")?,
                number("onGain")?,
                number("offGain")?,
            ],
        })
    });
    let axes = file.field(look, "rotationAxisType")?.1;
    Some(LookAt {
        id: file.u32(look, "ModifierID")? as i32,
        is_sideways_first: file.bytes(axes, 1)? == [1],
        most: sides([
            "UpLimitAngle",
            "DownLimitAngle",
            "RightLimitAngle",
            "LeftLimitAngle",
        ])?,
        least: sides([
            "UpMinimumAngle",
            "DownMinimumAngle",
            "RightMinimumAngle",
            "LeftMinimumAngle",
        ])?,
        senses: f32::from(file.i16(look, "SensingAngle")?),
        chains: chains.collect::<Option<_>>()?,
    })
}
