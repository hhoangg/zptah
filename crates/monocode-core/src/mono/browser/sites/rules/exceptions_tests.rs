//! What a Mono keeps as its exceptions to the global site-read choices.
use super::*;

fn rules(adapters: &[(&str, bool)], channels: &[(&str, bool)]) -> SiteRules {
    SiteRules {
        adapters: adapters
            .iter()
            .map(|(c, on)| (c.to_string(), *on))
            .collect(),
        channels: channels
            .iter()
            .map(|(s, on)| (s.to_string(), *on))
            .collect(),
        ..SiteRules::default()
    }
}

fn option(command: &str, name: &str, value: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    BTreeMap::from([(
        command.to_owned(),
        BTreeMap::from([(name.to_owned(), value.to_owned())]),
    )])
}

#[test]
fn a_choice_that_says_what_the_global_one_says_is_no_exception() {
    let registry = Registry::bundled();
    let global = rules(&[("hn.top", false)], &[("arxiv", false)]);
    let mono = rules(
        &[
            ("hn.top", false),
            ("hn.search", false),
            ("arxiv.search", true),
        ],
        &[("arxiv", false), ("hn", true)],
    );
    let found = mono.exceptions(&global, &registry);
    // hn.top and arxiv follow the global setting; hn.search is off against the default, and
    // `true` is what an unset command already is.
    assert_eq!(found.adapters, ["hn.search"]);
    assert!(found.channels.is_empty());
    assert_eq!(found.count(), 1);
    assert!(!found.is_empty());
}

#[test]
fn a_default_is_an_exception_only_against_the_global_default_or_the_adapters_own() {
    let registry = Registry::bundled();
    let own = registry
        .get("hn.top")
        .unwrap()
        .options()
        .into_iter()
        .find(|o| o.name == "limit")
        .unwrap()
        .default;
    let mut global = SiteRules::default();
    let mut mono = SiteRules {
        options: option("hn.top", "limit", "7"),
        ..SiteRules::default()
    };
    assert_eq!(
        mono.exceptions(&global, &registry).options,
        [("hn.top".to_owned(), "limit".to_owned())]
    );
    // The global default is now the same value: nothing differs.
    global.options = option("hn.top", "limit", "7");
    assert!(mono.exceptions(&global, &registry).is_empty());
    // A value the adapter has on its own is no exception when nothing global is saved.
    global.options.clear();
    mono.options = option("hn.top", "limit", &own);
    assert!(mono.exceptions(&global, &registry).is_empty());
}

#[test]
fn keep_exceptions_drops_the_rest_and_leaves_the_switch_alone() {
    let registry = Registry::bundled();
    let global = rules(&[("hn.top", false)], &[("youtube", false)]);
    let mut mono = rules(
        &[("hn.top", false), ("hn.search", false)],
        &[("youtube", false), ("hn", false)],
    );
    mono.options = option("hn.top", "limit", "7");
    mono.reads_off = true;
    mono.keep_exceptions(&global, &registry);
    assert_eq!(mono.adapters, rules(&[("hn.search", false)], &[]).adapters);
    assert_eq!(mono.channels, rules(&[], &[("hn", false)]).channels);
    assert_eq!(mono.options["hn.top"]["limit"], "7");
    assert!(
        mono.reads_off,
        "the Mono's own switch is not a global choice"
    );
    // Once the global default matches, the saved value goes away with its empty map.
    let mut global = global;
    global.options = option("hn.top", "limit", "7");
    mono.keep_exceptions(&global, &registry);
    assert!(mono.options.is_empty());
}
