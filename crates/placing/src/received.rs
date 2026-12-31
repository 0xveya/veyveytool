//! Reading what somebody else passed on, which may be from another version,
//! broken, or made to be a nuisance.
use super::{Changed, Item, NAME_LENGTH, Own, Placing};
use serde_json::{Map, Value};
use veyveytool_share_code::{clean_name, known};

const MOST_GROUPS: usize = 64;
/// In one group.
const MOST_ITEMS: usize = 400;
/// Keys and ids have at most this many bytes.
const KEY_LENGTH: usize = 80;

/// Whether something can be a key as it is.
pub fn is_key(text: &str) -> bool {
    !text.is_empty() && text.len() <= KEY_LENGTH && !text.contains(char::is_control)
}

fn fields(value: &Value) -> impl Iterator<Item = (&String, &Map<String, Value>)> {
    let fields = value.as_object().into_iter().flatten();
    fields.filter_map(|(key, value)| Some((key, value.as_object()?)))
}

fn texts(value: Option<&Value>) -> Option<impl Iterator<Item = &str>> {
    Some(value?.as_array()?.iter().filter_map(Value::as_str))
}

fn name(value: Option<&Value>) -> Option<String> {
    let name = clean_name(value?.as_str()?, NAME_LENGTH);
    (!name.is_empty()).then_some(name)
}

impl Placing {
    /// Takes what makes sense here and leaves out the rest. `is_known` says
    /// whether there's a control with an id.
    pub fn received(value: &Value, is_known: impl Fn(&str) -> bool) -> Self {
        let item = |text: &str| match Item::from(text.to_owned()) {
            Item::Control(id) => is_known(&id).then_some(Item::Control(id)),
            Item::Heading(text) => Some(Item::Heading(clean_name(&text, NAME_LENGTH))),
            Item::Space => Some(Item::Space),
        };
        let mut placing = Self::default();
        let groups = fields(&value["groups"]).filter(|(key, _)| is_key(key));
        for (key, group) in groups.take(MOST_GROUPS) {
            let items = texts(group.get("items"));
            let pane = group.get("pane").and_then(Value::as_str);
            let changed = Changed {
                pane: pane.filter(|pane| is_key(pane)).map(str::to_owned),
                title: name(group.get("title")),
                items: items.map(|items| items.filter_map(item).take(MOST_ITEMS).collect()),
            };
            if changed != Changed::default() {
                placing.groups.insert(key.clone(), changed);
            }
        }
        for id in texts(value.get("without")).into_iter().flatten() {
            if is_known(id) && !placing.is_without(id) {
                placing.without.push(id.to_owned());
            }
        }
        for (id, own) in fields(&value["controls"]).filter(|(id, _)| is_known(id)) {
            let own: Own = known(own);
            let name = own.name.map(|name| clean_name(&name, NAME_LENGTH));
            placing.set_own(id, Own { name, ..own });
        }
        placing
    }
}
