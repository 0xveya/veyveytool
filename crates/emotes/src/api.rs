//! 7TV's GraphQL API, version 4 (<https://7tv.io/v4/gql/playground>).
use crate::fetch::fetch;
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::json;
use veyveytool_avif::{MAX_FRAMES, MAX_PIXELS};
use veyveytool_fuzzy::distance;
use veyveytool_icons::PictureId;

const API: &str = "https://7tv.io/v4/gql";
const FILES: &str = "https://cdn.7tv.app/emote";

/// How many emotes a search answers with.
const RESULTS: usize = 40;
/// The most an answer of the API may have, in bytes.
const MAX_ANSWER: usize = 1 << 20;
/// The most a picture in the list of results may have.
const MAX_PREVIEW: usize = 256 << 10;
/// The most an emote may have, moving or not.
pub(crate) const MAX_EMOTE: usize = 2 << 20;

const FIELDS: &str = "id defaultName owner { mainConnection { platformDisplayName } } \
                      images { url mime size width height frameCount }";

/// What someone typed to find an emote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Query {
    /// Too little to search for.
    Empty,
    Text(String),
    /// A link to one emote, or its id.
    Emote(PictureId),
    /// A link to something else.
    OtherLink,
}

impl Query {
    pub fn parse(text: &str) -> Self {
        let text = text.trim();
        let address = (text.strip_prefix("https://")).or_else(|| text.strip_prefix("http://"));
        let address = address.unwrap_or(text);
        let address = address.strip_prefix("www.").unwrap_or(address);
        if let Some(id) = PictureId::emote(text) {
            return Self::Emote(id);
        }
        // Emotes are at 7tv.app/emotes/<id>, their files at
        // cdn.7tv.app/emote/<id>/4x.avif.
        let path = ["7tv.app/", "old.7tv.app/", "cdn.7tv.app/"]
            .iter()
            .find_map(|host| address.strip_prefix(host));
        if let Some(path) = path {
            let mut parts = path.split(['/', '?', '#']);
            let is_emote = matches!(parts.next(), Some("emotes" | "emote"));
            let id = parts.next().filter(|_| is_emote).and_then(PictureId::emote);
            return id.map_or(Self::OtherLink, Self::Emote);
        }
        if text.contains("://") {
            return Self::OtherLink;
        }
        if text.chars().count() < 2 {
            return Self::Empty;
        }
        Self::Text(text.chars().take(100).collect())
    }
}

/// An emote as 7TV lists it, with the files of it that are used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emote {
    pub id: PictureId,
    pub name: String,
    /// Who uploaded it, if that's known.
    pub owner: String,
    still: Option<String>,
    file: Option<String>,
}

impl Emote {
    /// Downloads the picture for a list of results, which doesn't move.
    pub fn preview(&self) -> Result<Vec<u8>> {
        self.fetch(self.still.as_deref(), MAX_PREVIEW)
    }

    /// Downloads the emote itself.
    pub fn download(&self) -> Result<Vec<u8>> {
        self.fetch(self.file.as_deref(), MAX_EMOTE)
    }

    fn fetch(&self, file: Option<&str>, limit: usize) -> Result<Vec<u8>> {
        let file = file.with_context(|| format!("{} has no picture that fits", self.name))?;
        fetch(&format!("{FILES}/{}/{file}", self.id.as_str()), None, limit)
    }
}

#[derive(Deserialize)]
struct Answer<T> {
    data: Option<T>,
    #[serde(default)]
    errors: Vec<ApiError>,
}

#[derive(Deserialize)]
struct ApiError {
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
struct Emotes<T> {
    emotes: T,
}

#[derive(Deserialize)]
struct Found {
    search: Items,
}

#[derive(Deserialize)]
struct Items {
    items: Vec<Listed>,
}

#[derive(Deserialize)]
struct One {
    emote: Option<Listed>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    id: String,
    default_name: String,
    #[serde(default)]
    owner: Option<Owner>,
    #[serde(default)]
    images: Vec<File>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Owner {
    main_connection: Option<Connection>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Connection {
    platform_display_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    url: String,
    mime: String,
    size: u64,
    width: u64,
    height: u64,
    frame_count: u64,
}

impl File {
    /// The name the file has on 7TV's server, if it's one of a known kind.
    fn name(&self) -> Option<&str> {
        let (_, name) = self.url.rsplit_once('/')?;
        let scale = name.strip_suffix(".avif")?;
        let scale = scale.strip_suffix("_static").unwrap_or(scale);
        (self.mime == "image/avif" && matches!(scale, "1x" | "2x" | "3x" | "4x")).then_some(name)
    }

    fn pixels(&self) -> u64 {
        (self.width.saturating_mul(self.height)).saturating_mul(self.frame_count)
    }
}

/// The largest file up to twice the basic size that's within the limits.
fn best<'a>(files: impl Iterator<Item = &'a File>, max_bytes: usize) -> Option<String> {
    files
        .filter(|file| file.size <= max_bytes as u64 && file.pixels() <= MAX_PIXELS)
        .filter(|file| file.frame_count <= MAX_FRAMES as u64)
        .filter_map(|file| Some((file.height, file.name()?)))
        .filter(|(_, name)| name.starts_with(['1', '2']))
        .max_by_key(|(height, _)| *height)
        .map(|(_, name)| name.to_owned())
}

/// Text from someone else, on one line and not endless.
fn tidy(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).take(100).collect();
    text.trim().to_owned()
}

impl Listed {
    fn into_emote(self) -> Option<Emote> {
        let still = |file: &&File| file.frame_count <= 1;
        let picture = best(self.images.iter().filter(still), MAX_PREVIEW);
        let moving = best(self.images.iter().filter(|file| !still(file)), MAX_EMOTE);
        let owner = self.owner.and_then(|owner| owner.main_connection);
        Some(Emote {
            id: PictureId::emote(&self.id)?,
            name: tidy(&self.default_name),
            owner: owner.map_or(String::new(), |owner| tidy(&owner.platform_display_name)),
            // One that's too much to play stands still.
            file: moving.or_else(|| picture.clone()),
            still: picture,
        })
    }
}

fn read<T: serde::de::DeserializeOwned>(answer: &[u8]) -> Result<T> {
    let answer: Answer<T> = serde_json::from_slice(answer).context("7TV's answer can't be read")?;
    match (answer.data, answer.errors.first()) {
        (Some(data), _) => Ok(data),
        (None, Some(error)) => bail!("7TV says: {}", tidy(&error.message)),
        (None, None) => bail!("7TV's answer is empty"),
    }
}

fn ask<T: serde::de::DeserializeOwned>(query: &str, variables: serde_json::Value) -> Result<T> {
    let body = json!({ "query": query, "variables": variables }).to_string();
    let answer: Emotes<T> = read(&fetch(API, Some(body.as_bytes()), MAX_ANSWER)?)?;
    Ok(answer.emotes)
}

/// Emotes with a name like `text`, the closest first and the most used ones
/// before others that are as close. Those for adults are left out.
pub fn search(text: &str) -> Result<Vec<Emote>> {
    // Names have no spaces, and 7TV finds little if there's one.
    let text: String = text.split_whitespace().collect();
    let query = format!(
        "query($text: String!, $count: Int!) {{ emotes {{ search(query: $text, \
         sort: {{ sortBy: TOP_ALL_TIME, order: DESCENDING }}, filters: {{ nsfw: false }}, \
         page: 1, perPage: $count) {{ items {{ {FIELDS} }} }} }} }}"
    );
    let found: Found = ask(&query, json!({ "text": text, "count": RESULTS }))?;
    let mut found = emotes(found);
    // It also knows them by tags, so names that aren't close stay, at the end.
    found.sort_by_cached_key(|emote| distance(&text, &emote.name).unwrap_or(u32::MAX));
    Ok(found)
}

fn emotes(found: Found) -> Vec<Emote> {
    (found.search.items.into_iter().take(RESULTS))
        .filter_map(Listed::into_emote)
        .filter(|emote| emote.file.is_some())
        .collect()
}

/// The emote with this id, if there's one.
pub fn lookup(id: &PictureId) -> Result<Option<Emote>> {
    let query = format!("query($id: Id!) {{ emotes {{ emote(id: $id) {{ {FIELDS} }} }} }}");
    let one: One = ask(&query, json!({ "id": id }))?;
    Ok(one.emote.and_then(Listed::into_emote))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: &str = "01F6MQ33FG000FFJ97ZB8MWV52";
    const OLD: &str = "60ae7316f7c927fad14e6ca2";

    fn id(text: &str) -> PictureId {
        PictureId::emote(text).unwrap()
    }

    #[test]
    fn links_to_an_emote_are_told_from_text() {
        for link in [
            format!("https://7tv.app/emotes/{NEW}"),
            format!(" http://www.7tv.app/emotes/{NEW}?from=chat "),
            format!("7tv.app/emotes/{NEW}/"),
            format!("https://cdn.7tv.app/emote/{NEW}/4x.avif"),
            format!("https://cdn.7tv.app/emote/{NEW}/4x.webp"),
            format!("https://old.7tv.app/emotes/{NEW}"),
            format!(" {NEW} "),
            NEW.to_lowercase(),
        ] {
            assert_eq!(Query::parse(&link), Query::Emote(id(NEW)), "{link}");
        }
        let old = Query::parse(&format!("https://7tv.app/emotes/{OLD}"));
        assert_eq!(old, Query::Emote(id(OLD)));
        assert_eq!(Query::parse(OLD), Query::Emote(id(OLD)));
        for link in [
            "https://7tv.app/users/01F6MQ33FG000FFJ97ZB8MWV52",
            "https://7tv.app/emotes/../../x",
            "https://example.com/emotes/01F6MQ33FG000FFJ97ZB8MWV52",
            "https://7tv.app.example.com/emotes/01F6MQ33FG000FFJ97ZB8MWV52",
            "https://not7tv.app/emotes/01F6MQ33FG000FFJ97ZB8MWV52",
        ] {
            assert_eq!(Query::parse(link), Query::OtherLink, "{link}");
        }
        assert_eq!(Query::parse(" catJAM "), Query::Text("catJAM".into()));
        assert_eq!(Query::parse(" c"), Query::Empty);
    }

    fn file(name: &str, size: u64, side: u64, frames: u64) -> serde_json::Value {
        json!({
            "url": format!("https://example.com/{name}"), "mime": "image/avif", "size": size,
            "width": side, "height": side, "scale": 1, "frameCount": frames,
        })
    }

    fn listed(files: &[serde_json::Value]) -> Emote {
        let answer = json!({ "data": { "emotes": { "search": { "items": [{
            "id": NEW, "defaultName": "cat\nJAM", "owner": null, "images": files,
        }]}}}});
        let answer: Emotes<Found> = read(answer.to_string().as_bytes()).unwrap();
        emotes(answer.emotes).remove(0)
    }

    #[test]
    fn the_files_used_are_the_ones_that_fit() {
        let emote = listed(&[
            file("4x.avif", 9000, 128, 20),
            file("2x.avif", 5000, 64, 20),
            file("1x.avif", 3000, 32, 20),
            file("2x_static.avif", 900, 64, 1),
            file("1x_static.avif", 400, 32, 1),
        ]);
        assert_eq!(emote.name, "catJAM");
        assert_eq!(emote.file.as_deref(), Some("2x.avif"));
        assert_eq!(emote.still.as_deref(), Some("2x_static.avif"));
        // Too big in one way or another.
        let emote = listed(&[
            file("2x.avif", 1 << 30, 64, 20),
            file("1x.avif", 3000, 32, 20),
            file("2x_static.avif", 900, 64, 1),
        ]);
        assert_eq!(emote.file.as_deref(), Some("1x.avif"));
        let emote = listed(&[
            file("2x.avif", 5000, 64, 1001),
            file("1x_static.avif", 400, 32, 1),
        ]);
        assert_eq!(emote.file.as_deref(), Some("1x_static.avif"));
        let emote = listed(&[
            file("2x.avif", 5000, 64, u64::MAX),
            file("1x_static.avif", 400, 32, 1),
        ]);
        assert_eq!(emote.file.as_deref(), Some("1x_static.avif"));
    }

    #[test]
    fn only_known_file_names_are_asked_for() {
        let emote = listed(&[
            file("2x.avif", 900, 64, 1),
            file("2x..avif", 900, 65, 1),
            file("2x.avif?a=/../..", 900, 66, 1),
        ]);
        assert_eq!(emote.still.as_deref(), Some("2x.avif"));
    }

    #[test]
    fn errors_are_told_and_nonsense_is_refused() {
        let error = |text: &str| read::<One>(text.as_bytes()).err().unwrap().to_string();
        assert_eq!(
            error(r#"{"data":null,"errors":[{"message":"no\nway"}]}"#),
            "7TV says: noway"
        );
        assert_eq!(error("<html>"), "7TV's answer can't be read");
        assert_eq!(error("{}"), "7TV's answer is empty");
    }
}
