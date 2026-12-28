use packrat_application::{AssetProfile, AssetWithTags, rank_locations};
use packrat_domain::asset::{Asset, AssetDescription, AssetId, AssetName, AssetTimestamp};
use packrat_domain::tag::{Tag, TagId, TagName};
use packrat_domain::tenant::TenantId;

#[derive(Default)]
struct Home(Vec<AssetWithTags>);

impl Home {
    fn add(&mut self, name: &str, parent: Option<AssetId>, holds: bool, tags: &[&str]) -> AssetId {
        let id = AssetId::from(self.0.len() as i64 + 1);
        let tenant_id = TenantId::from(1);
        let asset = Asset {
            id,
            tenant_id,
            name: AssetName::from(name),
            description: None,
            parent,
            is_container: holds,
            created: AssetTimestamp::static_for_tests(),
            photo: None,
            deleted: None,
        };
        let tags = tags
            .iter()
            .map(|name| Tag::new(TagId::from(1), tenant_id, TagName::from(*name)))
            .collect();
        self.0.push(AssetWithTags::new(asset, tags));
        id
    }

    fn container(&mut self, name: &str, tags: &[&str]) -> AssetId {
        self.add(name, None, true, tags)
    }

    fn fill(&mut self, container: AssetId, contents: &[(&str, &[&str])]) {
        for (name, tags) in contents {
            self.add(name, Some(container), false, tags);
        }
    }

    fn describe(&mut self, id: AssetId, description: &str) {
        let asset = self.0.iter_mut().find(|a| a.asset.id == id).unwrap();
        asset.asset.description = AssetDescription::parse(description);
    }

    fn suggest(&self, name: &str, tags: &[&str]) -> Vec<(String, Vec<String>)> {
        self.suggest_for(&profile(name, tags))
    }

    fn suggest_for(&self, profile: &AssetProfile) -> Vec<(String, Vec<String>)> {
        rank_locations(profile, &self.0)
            .into_iter()
            .map(|s| {
                let reasons = s.reasons.iter().map(ToString::to_string).collect();
                (s.name.as_str().to_string(), reasons)
            })
            .collect()
    }

    fn names(&self, name: &str, tags: &[&str]) -> Vec<String> {
        names(self.suggest(name, tags))
    }
}

fn names(suggestions: Vec<(String, Vec<String>)>) -> Vec<String> {
    suggestions.into_iter().map(|(name, _)| name).collect()
}

fn profile(name: &str, tags: &[&str]) -> AssetProfile {
    AssetProfile {
        id: None,
        name: name.to_string(),
        description: None,
        tags: tags.iter().map(|t| TagName::from(*t)).collect(),
    }
}

#[test]
fn a_container_is_suggested_for_the_tags_of_what_it_holds() {
    let mut home = Home::default();
    let loft = home.container("Loft", &[]);
    home.fill(loft, &[("Tent", &["Camping"]), ("Stove", &["camping"])]);
    let drawer = home.container("Drawer", &[]);
    home.fill(drawer, &[("Fork", &["Cutlery"])]);

    assert_eq!(
        home.suggest("Lantern", &["CAMPING"]),
        [("Loft".into(), vec!["Holds 2 things tagged Camping".into()])]
    );
}

fn household() -> Home {
    let mut home = Home::default();
    let garage = home.container("Garage", &[]);
    home.fill(
        garage,
        &[
            ("Lawn mower", &["Garden"]),
            ("Bicycle", &["Sport", "Outdoors"]),
            ("Bike pump", &["Sport"]),
            ("Red paint", &["Decorating"]),
            ("White paint", &["Decorating"]),
            ("Paint roller", &["Decorating"]),
            ("Ladder", &["Tools"]),
            ("Snow shovel", &["Garden"]),
            ("Hedge trimmer", &["Garden", "Tools"]),
            ("Car jack", &["Car"]),
            ("Jump leads", &["Car", "Electrical"]),
            ("Screen wash", &["Car"]),
            ("Folding chairs", &["Camping", "Garden"]),
            ("Barbecue", &["Garden", "Cooking"]),
            ("Football", &["Sport"]),
            ("Skateboard", &["Sport"]),
            ("Watering can", &["Garden"]),
            ("Extension lead", &["Electrical"]),
            ("Old door handles", &["Hardware"]),
            ("Bag of cement", &["Hardware"]),
        ],
    );
    let toolbox = home.add("Red toolbox", Some(garage), true, &["Tools"]);
    home.fill(
        toolbox,
        &[
            ("Claw hammer", &["Tools"]),
            ("Phillips screwdriver", &["Tools"]),
            ("Flat screwdriver", &["Tools"]),
            ("Adjustable spanner", &["Tools"]),
            ("Pliers", &["Tools"]),
            ("Tape measure", &["Tools"]),
        ],
    );
    let screws = home.add("Screw organiser", Some(garage), true, &["Hardware"]);
    home.fill(
        screws,
        &[
            ("Wood screws 40mm", &["Hardware"]),
            ("Wall plugs", &["Hardware"]),
            ("M6 bolts", &["Hardware"]),
        ],
    );
    let kitchen = home.container("Kitchen", &[]);
    home.fill(
        kitchen,
        &[
            ("Kettle", &["Cooking", "Electrical"]),
            ("Toaster", &["Cooking", "Electrical"]),
            ("Stand mixer", &["Cooking", "Electrical"]),
            ("Frying pan", &["Cooking"]),
            ("Saucepan set", &["Cooking"]),
        ],
    );
    let cutlery = home.add("Cutlery drawer", Some(kitchen), true, &[]);
    home.fill(
        cutlery,
        &[
            ("Forks", &["Cooking"]),
            ("Butter knives", &["Cooking"]),
            ("Tin opener", &["Cooking"]),
        ],
    );
    let junk = home.add("Junk drawer", Some(kitchen), true, &[]);
    home.describe(junk, "Batteries, chargers and odds and ends");
    home.fill(
        junk,
        &[
            ("AA batteries", &["Electrical"]),
            ("Old phone charger", &["Electrical"]),
            ("Sellotape", &["Stationery"]),
            ("Takeaway menus", &[]),
            ("Spare keys", &[]),
        ],
    );
    let loft = home.container("Loft", &[]);
    home.fill(
        loft,
        &[
            ("Christmas tree", &["Christmas"]),
            ("Christmas lights", &["Christmas", "Electrical"]),
            ("Suitcase", &["Travel"]),
            ("Baby clothes", &["Clothes"]),
        ],
    );
    let camping = home.add("Camping box", Some(loft), true, &[]);
    home.fill(
        camping,
        &[
            ("Tent", &["Camping"]),
            ("Sleeping bag", &["Camping"]),
            ("Camping stove", &["Camping", "Cooking"]),
            ("Head torch", &["Camping", "Electrical"]),
        ],
    );
    home.add("Sewing box", None, true, &["Sewing"]);
    home.container("Shelf", &[]);
    home
}

fn assert_best(home: &Home, name: &str, tags: &[&str], location: &str, reasons: &[&str]) {
    let suggestions = home.suggest(name, tags);
    let best = suggestions.first().map(|(name, reasons)| {
        let reasons: Vec<&str> = reasons.iter().map(String::as_str).collect();
        (name.as_str(), reasons)
    });
    assert_eq!(best, Some((location, reasons.to_vec())), "{name} {tags:?}");
}

#[test]
fn household_things_go_where_a_person_would_look() {
    let home = household();

    for (name, tags, location, reasons) in [
        (
            "Hammer",
            &["Tools"][..],
            "Red toolbox",
            &["Holds 6 things tagged Tools", "Holds Claw hammer"][..],
        ),
        ("Tent pegs", &[], "Camping box", &["Holds Tent"]),
        (
            "Gas canister",
            &["Camping", "Cooking"],
            "Camping box",
            &[
                "Holds 4 things tagged Camping",
                "Holds 1 thing tagged Cooking",
            ],
        ),
        (
            "Bread knife",
            &[],
            "Cutlery drawer",
            &["Holds Butter knives"],
        ),
        (
            "AAA battery",
            &["Electrical"],
            "Junk drawer",
            &[
                "Holds 2 things tagged Electrical",
                "Description mentions “battery”",
            ],
        ),
        (
            "Self-tapping screws",
            &[],
            "Screw organiser",
            &["Name matches “screws”"],
        ),
        (
            "Secateurs",
            &["Garden"],
            "Garage",
            &["Holds 6 things tagged Garden"],
        ),
        (
            "Paint brush",
            &[],
            "Garage",
            &["Holds 3 things matching “paint”"],
        ),
        (
            "Baubles",
            &["Christmas"],
            "Loft",
            &["Holds 2 things tagged Christmas"],
        ),
        ("Needles", &["Sewing"], "Sewing box", &["Tagged Sewing"]),
    ] {
        assert_best(&home, name, tags, location, reasons);
    }
}

#[test]
fn nothing_is_suggested_without_a_good_match() {
    let home = household();

    for (name, tags) in [
        ("", &[][..]),
        ("Passport", &["Documents"]),
        ("Red scarf", &[]),
        ("Lunch box", &[]),
        ("The big old thing for the box", &[]),
    ] {
        assert_eq!(home.suggest(name, tags), [], "{name}");
    }
    assert_eq!(Home::default().suggest("Hammer", &["Tools"]), []);
}

#[test]
fn a_shared_tag_outweighs_matching_words() {
    let mut home = Home::default();
    let words = home.container("Climbing rope", &[]);
    home.fill(words, &[("Climbing rope", &[]), ("Climbing rope bag", &[])]);
    let tagged = home.container("Loft", &[]);
    home.fill(tagged, &[("Tent", &["Outdoors"]), ("Kite", &["Outdoors"])]);

    assert_eq!(
        home.names("Climbing rope", &["Outdoors"]),
        ["Loft", "Climbing rope"]
    );
}

#[test]
fn an_empty_container_is_suggested_from_its_own_details() {
    let mut home = Home::default();
    home.container("Toolbox", &[]);
    home.container("Blue crate", &["Camping"]);
    let drawer = home.container("Drawer", &[]);
    home.describe(drawer, "For batteries");
    home.container("Shelf", &[]);

    assert_eq!(
        home.suggest("Spanner", &["Tool"]),
        [("Toolbox".into(), vec!["Name matches “tool”".into()])]
    );
    assert_eq!(
        home.suggest("Lantern", &["camping"]),
        [("Blue crate".into(), vec!["Tagged Camping".into()])]
    );
    assert_eq!(
        home.suggest("AA battery", &[]),
        [(
            "Drawer".into(),
            vec!["Description mentions “battery”".into()]
        )]
    );
}

#[test]
fn a_tag_found_everywhere_does_not_hide_a_telling_one() {
    let mut home = Home::default();
    for i in 0..8 {
        let id = home.container(&format!("Cupboard {i}"), &[]);
        home.fill(id, &[("Vase", &["Household"]), ("Lamp", &["Household"])]);
    }
    let loft = home.container("Loft", &[]);
    home.fill(
        loft,
        &[
            ("Tent", &["Household", "Camping"]),
            ("Rug", &["Household"]),
            ("Fan", &["Household"]),
        ],
    );

    assert_eq!(home.names("Lantern", &["Household", "Camping"]), ["Loft"]);
    assert_eq!(home.names("Lantern", &["Household"]), [] as [&str; 0]);
}

#[test]
fn a_huge_container_does_not_win_by_size() {
    let mut home = Home::default();
    let garage = home.container("Garage", &[]);
    for i in 0..100 {
        let tags: &[&str] = if i < 8 { &["Camping"] } else { &["Garden"] };
        home.fill(garage, &[(&format!("Gadget {i}"), tags)]);
    }
    let crate_ = home.container("Crate", &[]);
    home.fill(crate_, &[("Tent", &["Camping"]), ("Stove", &["Camping"])]);

    assert_eq!(home.names("Lantern", &["Camping"]), ["Crate", "Garage"]);
}

#[test]
fn a_wordy_description_does_not_outweigh_the_name() {
    let mut home = Home::default();
    let office = home.container("Office", &[]);
    home.fill(
        office,
        &[
            ("Printer paper", &[]),
            ("Receipt folder", &[]),
            ("Desk lamp", &[]),
        ],
    );
    let loft = home.container("Loft", &[]);
    home.fill(loft, &[("Tent", &[]), ("Tent pegs", &[])]);

    let mut tent = profile("Tent", &[]);
    tent.description =
        AssetDescription::parse("Receipt is in the folder, printer paper copy by the desk lamp");

    assert_eq!(names(home.suggest_for(&tent))[0], "Loft");
}

#[test]
fn ties_are_ordered_by_name_whatever_order_assets_arrive_in() {
    let mut home = Home::default();
    for name in ["crate", "Basket", "Crate", "Alcove"] {
        home.container(name, &["Toys"]);
    }
    home.container("Shelf", &[]);
    let expected = rank_locations(&profile("Robot", &["Toys"]), &home.0);
    let ids: Vec<i64> = expected.iter().map(|s| s.id.into()).collect();
    assert_eq!(ids, [4, 2, 1]);

    home.0.reverse();
    assert_eq!(
        rank_locations(&profile("Robot", &["Toys"]), &home.0),
        expected
    );
}

#[test]
fn an_asset_is_never_suggested_a_location_inside_itself() {
    let mut home = Home::default();
    let toolbox = home.container("Toolbox", &["Tools"]);
    let tray = home.add("Tool tray", Some(toolbox), true, &["Tools"]);
    home.add("Tool roll", Some(tray), true, &["Tools"]);
    home.container("Workbench", &["Tools"]);
    for name in ["Loft", "Kitchen", "Shelf", "Wardrobe"] {
        home.container(name, &[]);
    }

    let mut existing = profile("Toolbox", &["Tools"]);
    assert_eq!(names(home.suggest_for(&existing)).len(), 3);
    existing.id = Some(toolbox);
    assert_eq!(names(home.suggest_for(&existing)), ["Workbench"]);
}

#[test]
fn an_asset_is_not_a_reason_to_keep_it_where_it_is() {
    let mut home = Home::default();
    let drawer = home.container("Drawer", &[]);
    let hammer = home.add("Hammer", Some(drawer), false, &["Tools"]);

    let mut existing = profile("Hammer", &["Tools"]);
    existing.id = Some(hammer);

    assert_eq!(home.suggest_for(&existing), []);
}
