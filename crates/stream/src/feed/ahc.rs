//! [AutoHitCounter](https://github.com/borgCode/AutoHitCounter) sends its
//! page the settings for the looks and then the whole state.
use crate::Scene;
use serde_json::{Value, json};

pub fn data(scene: &Scene, style: &Value) -> Value {
    let mut splits = Vec::with_capacity(scene.splits.len());
    let mut group = "";
    for (index, row) in scene.splits.iter().enumerate() {
        if row.group != group {
            group = &row.group;
            // It has no end for a group, only the start of the next one.
            if !group.is_empty() {
                splits.push(json!({
                    "name": group, "hits": 0, "pb": 0, "diff": 0,
                    "isCurrent": false, "isParent": true,
                }));
            }
        }
        let best = row.best.unwrap_or(0);
        splits.push(json!({
            "name": row.name,
            "hits": row.hits,
            "pb": best,
            "diff": i64::from(row.hits) - i64::from(best),
            "isCurrent": index == scene.at,
            "isParent": false,
        }));
    }
    let farthest = scene.farthest.and_then(|farthest| {
        let mut rows = (splits.iter().enumerate()).filter(|(_, row)| row["isParent"] == false);
        rows.nth(farthest).map(|(index, _)| index)
    });
    let best = scene.best_hits.unwrap_or(0);
    json!({
        "config": style,
        "state": {
            "isRunComplete": scene.is_done(),
            "totalHits": scene.hits,
            "totalDiff": i64::from(scene.hits) - i64::from(best),
            "totalPb": best,
            "attemptCount": scene.attempts,
            "distancePb": farthest.map_or(json!(-1), |farthest| json!(farthest)),
            "inGameTime": clock(scene.time_ms),
            "gameName": scene.game,
            "profileName": scene.run,
            "splits": splits,
        },
    })
}

fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    format!("{hours:02}:{minutes:02}:{:02}", seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Row;

    #[test]
    fn groups_become_rows_of_their_own() {
        let row = |name: &str, group: &str| Row {
            name: name.into(),
            group: group.into(),
            hits: 2,
            best: Some(3),
            ..Row::default()
        };
        let scene = Scene {
            splits: vec![row("Gundyr", ""), row("Vordt", "Wall"), row("Tree", "Wall")],
            at: 2,
            farthest: Some(1),
            time_ms: 3_723_900,
            ..Scene::default()
        };
        let state = &data(&scene, &json!({}))["state"];
        let rows: Vec<_> = (state["splits"].as_array().unwrap().iter())
            .map(|row| (row["name"].as_str().unwrap(), row["isParent"] == true))
            .collect();
        assert_eq!(
            rows,
            [
                ("Gundyr", false),
                ("Wall", true),
                ("Vordt", false),
                ("Tree", false)
            ]
        );
        assert_eq!(state["splits"][3]["isCurrent"], true);
        assert_eq!(state["splits"][3]["diff"], -1);
        assert_eq!(state["distancePb"], 2, "counted with the group's row");
        assert_eq!(state["inGameTime"], "01:02:03");
    }
}
