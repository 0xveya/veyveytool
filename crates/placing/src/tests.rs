use super::*;

const SURVIVE: [&str; 3] = ["no-death", "no-damage", "no-hit"];
const GIVEN: [Given; 3] = [
    Given {
        pane: "switches",
        key: "Survive",
        ids: &SURVIVE,
    },
    Given {
        pane: "switches",
        key: "Infinite",
        ids: &["stamina", "fp"],
    },
    Given {
        pane: "values",
        key: "Values",
        ids: &["health"],
    },
];

fn groups(placing: &Placing) -> Vec<Group> {
    placing.groups(&GIVEN, |id| id != "gone")
}

fn shown(placing: &Placing) -> Vec<(String, String)> {
    (groups(placing).into_iter())
        .map(|group| {
            let items: Vec<String> = group.items.into_iter().map(String::from).collect();
            (group.key, items.join(" "))
        })
        .collect()
}

fn of(placing: &Placing, key: &str) -> String {
    let all = shown(placing);
    let group = all.into_iter().find(|(other, _)| other == key);
    group.map(|(_, items)| items).unwrap_or_default()
}

#[test]
fn a_page_nobody_touched_is_the_default() {
    let placing = Placing::default();
    assert_eq!(of(&placing, "Survive"), "no-death no-damage no-hit");
    assert!(placing.is_empty());
    assert_eq!(toml::to_string(&placing).unwrap(), "");
}

#[test]
fn a_control_moves_within_a_group_and_to_another() {
    let mut placing = Placing::default();
    assert!(placing.move_item(&groups(&placing.clone()), ("Survive", 2), ("Survive", 0)));
    assert_eq!(of(&placing, "Survive"), "no-hit no-death no-damage");
    assert!(!placing.move_item(&groups(&placing.clone()), ("Survive", 0), ("Survive", 0)));
    assert!(placing.put(&groups(&placing.clone()), "health", "Infinite", 1));
    assert_eq!(of(&placing, "Infinite"), "stamina health fp");
    assert_eq!(of(&placing, "Values"), "");
    // Back to the default, there's nothing left to keep.
    placing.put(&groups(&placing.clone()), "health", "Values", 0);
    placing.move_item(&groups(&placing.clone()), ("Survive", 0), ("Survive", 9));
    placing.tidy(&GIVEN);
    assert!(placing.is_empty(), "{placing:?}");
}

#[test]
fn hidden_controls_come_back_where_they_are_put() {
    let mut placing = Placing::default();
    assert!(placing.remove(&groups(&placing.clone()), ("Survive", 1), true));
    assert_eq!(of(&placing, "Survive"), "no-death no-hit");
    assert_eq!(placing.without().collect::<Vec<_>>(), ["no-damage"]);
    placing.put(&groups(&placing.clone()), "no-damage", "Infinite", 0);
    assert_eq!(of(&placing, "Infinite"), "no-damage stamina fp");
    assert_eq!(placing.without().count(), 0);
}

#[test]
fn a_group_of_ones_own_has_controls_of_any_page() {
    let mut placing = Placing::default();
    let key = placing.add_group("switches", "  Favourites ");
    assert_ne!(key, placing.add_group("values", "Other"));
    placing.put(&groups(&placing.clone()), "Utility/no-clip", &key, 0);
    placing.put(&groups(&placing.clone()), "no-hit", &key, 0);
    placing.insert(
        &groups(&placing.clone()),
        Item::Heading("Boss".into()),
        &key,
        1,
    );
    assert_eq!(of(&placing, &key), "no-hit # Boss Utility/no-clip");
    let group = groups(&placing).into_iter().find(|group| group.key == key);
    let group = group.unwrap();
    assert!(group.is_own && group.title.as_deref() == Some("Favourites"));
    assert_eq!(group.pane, "switches");
    // Its controls go home with it gone.
    assert!(placing.remove_group(&key) && !placing.remove_group("Survive"));
    assert_eq!(of(&placing, "Survive"), "no-death no-damage no-hit");
    assert!(!shown(&placing).iter().any(|(_, items)| items.contains('/')));
}

#[test]
fn groups_are_merged() {
    let mut placing = Placing::default();
    assert!(placing.merge(&groups(&placing.clone()), "Infinite", "Survive"));
    assert_eq!(
        of(&placing, "Survive"),
        "no-death no-damage no-hit stamina fp"
    );
    assert_eq!(of(&placing, "Infinite"), "");
    let key = placing.add_group("switches", "Mine");
    placing.put(&groups(&placing.clone()), "fp", &key, 0);
    assert!(placing.merge(&groups(&placing.clone()), &key, "Infinite"));
    assert_eq!(of(&placing, "Infinite"), "fp");
    assert!(!shown(&placing).iter().any(|(other, _)| *other == key));
}

#[test]
fn a_control_of_a_later_version_follows_its_neighbor() {
    let mut placing = Placing::default();
    placing.move_item(&groups(&placing.clone()), ("Survive", 2), ("Survive", 0));
    let later = [Given {
        pane: "switches",
        key: "Survive",
        ids: &["new", "no-death", "newer", "no-damage", "no-hit", "newest"],
    }];
    let groups = placing.groups(&later, |_| true);
    let ids: Vec<_> = groups[0].controls().collect();
    assert_eq!(
        ids,
        ["new", "no-hit", "newest", "no-death", "newer", "no-damage"]
    );
}

#[test]
fn lists_with_controls_that_are_gone_or_twice_are_read() {
    let text = "[groups.Survive]\nitems = ['gone', 'fp', 'fp', '# Text', '---', 'no-hit']\n\
                [groups.Infinite]\nitems = ['fp', 'stamina']\n\
                [groups.own-7]\ntitle = 'Mine'\npane = 'switches'\n\
                [controls.no-hit]\nname = 'Untouchable'\nspan = 2\nswitch = 'checkbox'\ncolor = 'good'";
    let placing: Placing = toml::from_str(text).unwrap();
    assert_eq!(
        of(&placing, "Survive"),
        "no-death no-damage fp # Text --- no-hit"
    );
    assert_eq!(of(&placing, "Infinite"), "stamina");
    let own = placing.own("no-hit").unwrap();
    assert_eq!((own.span, own.switch), (2, Some(Switch::Checkbox)));
    let again: Placing = toml::from_str(&toml::to_string(&placing).unwrap()).unwrap();
    assert_eq!(again, placing);
}

#[test]
fn what_is_different_about_a_control_is_kept_only_while_it_is() {
    let mut placing = Placing::default();
    let own = Own {
        name: Some(" Untouchable ".into()),
        span: 90,
        ..Own::default()
    };
    placing.set_own("no-hit", own);
    let own = placing.own("no-hit").unwrap().clone();
    assert_eq!((own.name.as_deref(), own.span), (Some("Untouchable"), 6));
    let own = Own {
        name: Some("  ".into()),
        span: 1,
        ..Own::default()
    };
    placing.set_own("no-hit", own);
    assert!(placing.is_empty());
}

#[test]
fn groups_get_other_names() {
    let mut placing = Placing::default();
    placing.rename_group("Survive", "Stay alive");
    let title = |placing: &Placing| groups(placing)[0].title.clone();
    assert_eq!(title(&placing).as_deref(), Some("Stay alive"));
    placing.rename_group("Survive", " ");
    assert!(title(&placing).is_none() && placing.is_empty());
}

#[test]
fn what_somebody_passed_on_keeps_only_what_makes_sense() {
    let value = serde_json::json!({
        "groups": {
            "Survive": {
                "items": ["no-hit", "# Fight\nnow", 7, "gone", "---", "no-hit"],
                "sparkles": true,
            },
            "own-1": { "pane": "switches", "title": "x".repeat(900), "items": ["fp"] },
            "Infinite": "nothing",
            "\n": { "title": "Broken" },
        },
        "without": ["no-death", "gone", "no-death", null],
        "controls": {
            "no-hit": { "name": "Mine\u{7}", "span": 200, "color": "none of them" },
            "gone": { "name": "Gone" },
        },
        "later": 1,
    });
    let placing = Placing::received(&value, |id| id != "gone");
    assert_eq!(of(&placing, "Survive"), "no-hit # Fightnow --- no-damage");
    assert_eq!(of(&placing, "own-1"), "fp");
    assert_eq!(placing.groups.len(), 2);
    let title = placing.groups["own-1"].title.as_deref();
    assert_eq!(title.map(str::len), Some(NAME_LENGTH));
    assert_eq!(placing.without().collect::<Vec<_>>(), ["no-death"]);
    let own = placing.own("no-hit").unwrap();
    assert_eq!(own.name.as_deref(), Some("Mine"));
    assert_eq!((own.span, own.color), (MOST_WIDE, None));
    assert!(placing.own("gone").is_none());

    // What this version wrote comes back as it was.
    let same = serde_json::to_value(&placing).unwrap();
    assert_eq!(Placing::received(&same, |_| true), placing);
    for broken in [serde_json::json!(null), serde_json::json!(["groups"])] {
        assert!(Placing::received(&broken, |_| true).is_empty());
    }
    let many: serde_json::Map<_, _> = (0..1000)
        .map(|at| {
            (
                format!("own-{at}"),
                serde_json::json!({ "pane": "switches" }),
            )
        })
        .collect();
    let many = serde_json::json!({ "groups": many });
    assert_eq!(Placing::received(&many, |_| true).groups.len(), 64);
}
