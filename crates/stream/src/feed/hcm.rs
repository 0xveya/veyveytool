//! [HitCounterManager](https://github.com/topeterk/HitCounterManager) writes
//! a file next to the page's folder that sets a variable. Times are in
//! milliseconds.
use crate::Scene;
use serde_json::{Map, Value, json};

pub const FILE: &str = "HitCounter.html";

/// Its names for the settings a page gets, and whether they're on at first.
const SHOWS: [(&str, &str, bool); 25] = [
    ("show_attempts", "ShowAttemptsCounter", true),
    ("show_headline", "ShowHeadline", true),
    ("show_footer", "ShowFooter", true),
    ("show_session_progress", "ShowSessionProgress", true),
    ("show_progress_bar", "ShowProgressBar", true),
    ("show_hits", "ShowHits", true),
    ("show_hitscombined", "ShowHitsCombined", true),
    ("show_numbers", "ShowNumbers", true),
    ("show_pb", "ShowPB", true),
    ("show_pb_totals", "ShowPBTotals", true),
    ("show_diff", "ShowDiff", true),
    ("show_time", "ShowTimeCurrent", true),
    ("show_time_diff", "ShowTimeDiff", false),
    ("show_time_pb", "ShowTimePB", false),
    ("show_time_footer", "ShowTimeFooter", false),
    ("show_duration", "ShowDurationCurrent", false),
    ("show_duration_diff", "ShowDurationDiff", false),
    ("show_duration_pb", "ShowDurationPB", false),
    ("show_duration_gold", "ShowDurationGold", false),
    ("high_contrast", "StyleUseHighContrast", false),
    ("high_contrast_names", "StyleUseHighContrastNames", false),
    ("use_roman", "StyleUseRoman", false),
    (
        "highlight_active_split",
        "StyleHightlightCurrentSplit",
        false,
    ),
    ("progress_bar_colored", "StyleProgressBarColored", true),
    ("subPB", "StyleSubscriptPB", false),
];

const NUMBERS: [(&str, &str); 5] = [
    ("subsplits_visibility", "SubSplitVisibility"),
    ("purpose", "Purpose"),
    ("severity", "Severity"),
    ("height", "StyleDesiredHeight"),
    ("width", "StyleDesiredWidth"),
];

pub fn data(scene: &Scene, style: &Value, now_ms: u64) -> Value {
    let is_on = |name: &str, or: bool| style[name].as_bool().unwrap_or(or);
    let number = |name: &str, or: i64| style[name].as_i64().unwrap_or(or);
    let text = |name: &str| style[name].as_str().filter(|text| !text.is_empty());

    let rows: Vec<_> = (scene.splits.iter().enumerate())
        .map(|(index, row)| {
            // The first split of a group leads the others.
            let before = index.checked_sub(1).map(|before| &scene.splits[before]);
            let is_sub = !row.group.is_empty() && before.is_some_and(|it| it.group == row.group);
            // Its pages put names into HTML as they are.
            json!([
                escape(&row.name),
                row.hits,
                row.best.unwrap_or(0),
                row.way,
                1,
                row.ms,
                row.best_ms,
                row.gold_ms,
                is_sub
            ])
        })
        .collect();
    let count = i64::try_from(rows.len()).unwrap_or(i64::MAX);
    let at = i64::try_from(scene.at).unwrap_or(count);
    let active = at.min(count - 1).max(0);
    let (first, last) = window(
        count,
        active,
        number("ShowSplitsCountFinished", 999),
        number("ShowSplitsCountUpcoming", 999),
    );
    // How far it went without a hit, now and ever.
    let session = scene
        .splits
        .iter()
        .take_while(|row| row.is_done && row.hits == 0);
    let mut data = Map::new();
    let mut set = |name: &str, value: Value| data.insert(name.into(), value);
    set("profile_name", escape(&scene.run).into());
    set("list", rows.into());
    set("session_progress", session.count().into());
    set("best_progress", scene.farthest.unwrap_or(0).into());
    set("run_active", 1.into());
    set("split_active", at.into());
    set("split_first", first.into());
    set("split_last", last.into());
    set("attempts", scene.attempts.into());
    for (theirs, setting, or) in SHOWS {
        set(theirs, is_on(setting, or).into());
    }
    for (theirs, setting) in NUMBERS {
        set(theirs, number(setting, 0).into());
    }
    if is_on("StyleUseCustom", false) {
        // Left out means that the page's own font stays.
        if let Some(name) = text("StyleFontName") {
            set("font_name", name.into());
        }
        set("font_url", text("StyleFontUrl").unwrap_or_default().into());
        set(
            "css_url",
            text("StyleCssUrl").unwrap_or("stylesheet.css").into(),
        );
    } else {
        set("font_url", "".into());
        set("css_url", "stylesheet.css".into());
    }
    if let Some(align) = text("StyleTableAlignment") {
        set("tblalign", align.into());
    }
    set("update_time", now_ms.into());
    set("timer_paused", (!scene.is_running).into());
    data.into()
}

/// The first and last split to show, always as many as asked for if there are
/// that many.
fn window(count: i64, active: i64, finished: i64, upcoming: i64) -> (i64, i64) {
    let (finished, upcoming) = (finished.clamp(0, 9999), upcoming.clamp(0, 9999));
    let (first, last) = if active < finished {
        (0, finished + upcoming)
    } else if count - active > upcoming {
        (active - finished, active + upcoming)
    } else {
        (count - 1 - upcoming - finished, count - 1)
    };
    (first.max(0), last.min(count - 1))
}

pub fn file(data: &Value) -> String {
    // So that no text can end the script.
    let data = data.to_string().replace('<', "\\u003c");
    format!("<!DOCTYPE html><meta charset=\"utf-8\"><script>var data = {data};</script>")
}

fn escape(text: &str) -> String {
    (text.replace('&', "&amp;").replace('<', "&lt;")).replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Row;

    #[test]
    fn as_many_splits_stay_visible_wherever_the_run_is() {
        let windows: Vec<_> = (0..7).map(|active| window(7, active, 3, 2)).collect();
        assert_eq!(
            windows,
            [(0, 5), (0, 5), (0, 5), (0, 5), (1, 6), (1, 6), (1, 6)]
        );
        assert_eq!(window(7, 3, 999, 999), (0, 6));
    }

    #[test]
    fn a_name_is_only_ever_text() {
        let scene = Scene {
            splits: vec![Row {
                name: "</script><img src=x>".into(),
                ..Row::default()
            }],
            ..Scene::default()
        };
        let data = data(
            &scene,
            &json!({ "StyleUseCustom": true, "StyleFontName": "Ubuntu" }),
            5,
        );
        assert_eq!(data["list"][0][0], "&lt;/script&gt;&lt;img src=x&gt;");
        assert_eq!(
            (&data["font_name"], &data["show_pb"]),
            (&json!("Ubuntu"), &json!(true))
        );
        let odd = json!({ "css_url": "</script>" });
        assert!(!file(&odd).contains("\"</script>"));
    }
}
