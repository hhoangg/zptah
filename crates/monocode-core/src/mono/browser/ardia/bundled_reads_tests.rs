//! Every bundled adapter run through `site_read` on its own fixture: the browser channel reads the
//! fixture page from the fake Ardia, the public channel gets the fixture reply from a fake
//! fetcher (no network). Each read must be allowed by the flow classifier (no card, never
//! `refused`) and must return the items of its `expected.json`. Adapters that ship off are turned
//! on for the run.
use super::act_tests::*;
use super::tests::*;
use crate::mono::browser::gate::{Policy, Upstream};
use crate::mono::browser::sites::{
    Adapter, BrowserRead, ChannelKind, Fetcher, PublicCall, Raw, Registry, SiteError, SiteRules,
};
use crate::mono::browser::BrowserLevel;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

struct Fixed(Raw);
impl Fetcher for Fixed {
    fn fetch(&self, _adapter: &Adapter, _call: &PublicCall) -> Result<Raw, SiteError> {
        Ok(self.0.clone())
    }
}

fn envelope(text: &str) -> Value {
    let start = text
        .find('{')
        .unwrap_or_else(|| panic!("no envelope: {text}"));
    serde_json::from_str(&text[start..]).unwrap_or_else(|e| panic!("{e}: {text}"))
}

#[test]
fn every_bundled_read_passes_the_flow_classifier_and_returns_its_fixture_items() {
    let registry = Registry::bundled();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/mono/browser/sites/fixtures");
    for adapter in registry.all() {
        let dir = root.join(adapter.command.replacen('.', "/", 1));
        let meta: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("meta.json")).unwrap()).unwrap();
        let browser = meta["channel"] == "browser";
        let body = ["reply.json", "reply.xml", "reply.vtt", "page.txt"]
            .iter()
            .find_map(|f| std::fs::read_to_string(dir.join(f)).ok())
            .unwrap();
        let expected: Vec<Value> =
            serde_json::from_str(&std::fs::read_to_string(dir.join("expected.json")).unwrap())
                .unwrap();
        let a = act_with(BrowserLevel::ReadOnly, no_limits());
        let fixed = Fixed(Raw {
            status: 200,
            body: if browser { String::new() } else { body.clone() },
            url: meta["url"].as_str().unwrap().to_owned(),
            retry_after_s: None,
        });
        a.up.set_sites(registry.clone(), Arc::new(fixed));
        let rules = SiteRules {
            adapters: registry.all().map(|a| (a.command.clone(), true)).collect(),
            ..Default::default()
        };
        a.up.policy_changed(&Policy::ardia(BrowserLevel::ReadOnly, vec![]).with_site(rules));
        if browser {
            assert_eq!(
                adapter.browser.as_ref().map(|b| b.read),
                Some(BrowserRead::Snapshot),
                "{}: browser reads use the snapshot",
                adapter.command
            );
            a.r.runner.lock().snapshot = Some(body);
        }
        // The args of the check; an adapter with no [check] (an owner-only list, a post that
        // needs a live id) takes the args its fixture's `meta.json` names.
        let args = match adapter.check.as_ref() {
            Some(c) => json!(c.args),
            None => meta.get("args").cloned().unwrap_or(json!({})),
        };
        let (error, text) = a.call(
            "site_read",
            json!({"command": adapter.command, "args": args, "limit": 100}),
        );
        assert!(!error, "{}: {text}", adapter.command);
        let e = envelope(&text);
        assert_eq!(e["ok"], true, "{}: {text}", adapter.command);
        assert_eq!(
            e["channel"],
            if browser { "browser" } else { "public" },
            "{}",
            adapter.command
        );
        assert_eq!(
            e["data"],
            Value::Array(expected),
            "{}: the read returns the items of its expected.json",
            adapter.command
        );
        assert!(
            a.cards().is_empty(),
            "{}: a bundled read never shows a card",
            adapter.command
        );
    }
    assert!(registry.all().any(|a| a.channels == [ChannelKind::Browser]));
}
