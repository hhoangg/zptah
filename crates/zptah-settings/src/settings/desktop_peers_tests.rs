//! Settings > Connections > Desktop peers: this desktop as an executor of another desktop of the
//! owner. The switch is off by default and needs the web identity; a desktop is confirmed only
//! after comparing both fingerprints, with a required selection; Revoke and the switch drop
//! what they cover at once.
use super::web_app_tests::{FP, click, events, paired, preview, set_web};
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mobile::{
    DeviceKind, Permission, WebStatus,
    host::{Device, PeerStatus, PendingPeer},
    peer_access::PeerDenyEntry,
    policy::PeerFlags,
};

const PEER_FP: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

fn on() -> PeerFlags {
    PeerFlags {
        enabled: true,
        accept_peer_commands: false,
        accept_peer_starts: false,
        accept_peer_direct: false,
    }
}

fn waiting() -> PendingPeer {
    PendingPeer {
        fingerprint: PEER_FP.into(),
        name: "Studio".into(),
        server_device_id: "peer-srv-1".into(),
        online: true,
    }
}

fn linked(id: &str) -> Device {
    Device {
        id: id.into(),
        name: "Studio".into(),
        fingerprint: PEER_FP.into(),
        push: None,
        kind: DeviceKind::Peer,
        permission: Permission::Control,
        projects: Some(vec!["p1".into()]),
        monos: Some(vec!["m1".into()]),
        server_device_id: Some("peer-srv-1".into()),
        created_at: Some(1),
        last_seen: None,
        accept_commands: true,
        read_sessions: false,
        accept_starts: false,
        accept_mono_create: false,
        created_monos: Vec::new(),
        accept_direct: false,
    }
}

fn show(
    window: &gpui::WindowHandle<super::web_app_tests::Preview>,
    visual: &mut VisualTestContext,
    peers: PeerStatus,
) {
    set_web(window, visual, |ctx| {
        ctx.web = Some(paired());
        ctx.peers = Some(peers);
        ctx.web_projects = vec![("p1".into(), "web".into()), ("p2".into(), "api".into())];
        ctx.web_monos = vec![
            ("m1".into(), "Atlas".into()),
            ("m2".into(), "Borealis".into()),
        ];
    });
}

fn drawn(visual: &mut VisualTestContext, selector: &'static str) -> bool {
    visual.debug_bounds(selector).is_some()
}

#[gpui::test]
fn the_switch_is_off_by_default_and_needs_the_web_identity(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    // Not paired with the web app: the switch is drawn but does nothing.
    set_web(&window, visual, |ctx| {
        ctx.web = Some(WebStatus::default());
        ctx.peers = Some(PeerStatus::default());
    });
    assert!(drawn(visual, "settings-toggle-desktop-peers"));
    click(visual, "settings-toggle-desktop-peers");
    assert!(events(&window, visual).is_empty());
    // Paired: it is off, shows no lists, and turns on with one click.
    show(&window, visual, PeerStatus::default());
    assert!(!drawn(visual, "settings-toggle-desktop-peers-accept"));
    click(visual, "settings-toggle-desktop-peers");
    assert_eq!(events(&window, visual), ["peers-enabled:true"]);
    // Shown on at once, with its second switch.
    assert!(drawn(visual, "settings-toggle-desktop-peers-accept"));
    click(visual, "settings-toggle-desktop-peers-accept");
    assert_eq!(
        events(&window, visual),
        ["peers-enabled:true", "peers-accept:true"]
    );
}

#[gpui::test]
fn turning_the_switch_off_drops_every_peer_from_the_page_at_once(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            rows: vec![linked("row-1")],
            pending: vec![waiting()],
            denied: vec![PeerDenyEntry {
                fingerprint: "00ff".repeat(16),
                revoked_at: 1,
            }],
            ..Default::default()
        },
    );
    for selector in [
        "peer-row-row-1",
        "peer-pending-fedcba9876543210",
        "peer-denied-00ff00ff00ff00ff",
    ] {
        assert!(drawn(visual, selector), "{selector}");
    }
    click(visual, "settings-toggle-desktop-peers");
    assert_eq!(events(&window, visual), ["peers-enabled:false"]);
    for selector in [
        "peer-row-row-1",
        "peer-pending-fedcba9876543210",
        "peer-denied-00ff00ff00ff00ff",
        "settings-toggle-desktop-peers-accept",
    ] {
        assert!(!drawn(visual, selector), "{selector}");
    }
}

#[gpui::test]
fn the_confirm_dialog_shows_both_fingerprints_and_needs_a_selection(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            pending: vec![waiting()],
            ..Default::default()
        },
    );
    assert!(!drawn(visual, "peer-confirm-dialog"));
    click(visual, "peer-confirm-fedcba9876543210");
    for selector in [
        "peer-confirm-dialog",
        "peer-confirm-name",
        "peer-confirm-peer-fp",
        "peer-confirm-own-fp",
        "peer-confirm-privacy",
        "peer-confirm-project-p1",
        "peer-confirm-mono-m1",
        "settings-peer-confirm-permission-read",
        "settings-peer-confirm-permission-control",
        "peer-confirm-ok",
        "peer-confirm-deny",
    ] {
        assert!(drawn(visual, selector), "{selector}");
    }
    // The dialog draws the other desktop's fingerprint, computed here, and this desktop's own.
    let prints = window
        .update(visual, |preview, _, cx| {
            preview.settings.read(cx).peer_dialog_prints()
        })
        .unwrap();
    assert_eq!(prints, Some((PEER_FP.to_owned(), FP.to_owned())));
    // Opening it sent nothing, and nothing is ticked: Confirm does nothing.
    assert!(events(&window, visual).is_empty());
    click(visual, "peer-confirm-ok");
    assert!(events(&window, visual).is_empty());
    assert!(drawn(visual, "peer-confirm-dialog"));
    // Projects alone, then Monos alone, are not a selection.
    click(visual, "peer-confirm-project-p1");
    click(visual, "peer-confirm-ok");
    assert!(events(&window, visual).is_empty());
    click(visual, "peer-confirm-project-p1");
    click(visual, "peer-confirm-mono-m1");
    click(visual, "peer-confirm-ok");
    assert!(events(&window, visual).is_empty());
    // Both lists ticked: Confirm sends exactly the ticked ids, read-only, commands off.
    click(visual, "peer-confirm-project-p2");
    click(visual, "peer-confirm-ok");
    assert_eq!(
        events(&window, visual),
        [format!(
            "peer-confirm:{PEER_FP}:Read:[\"p2\"]:[\"m1\"]:false"
        )]
    );
    assert!(!drawn(visual, "peer-confirm-dialog"));
}

#[gpui::test]
fn control_can_accept_commands_and_read_only_cannot(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            pending: vec![waiting()],
            ..Default::default()
        },
    );
    click(visual, "peer-confirm-fedcba9876543210");
    // Read-only has no Accept commands switch.
    assert!(!drawn(visual, "peer-confirm-accept"));
    click(visual, "settings-peer-confirm-permission-control");
    assert!(drawn(visual, "peer-confirm-accept"));
    click(visual, "peer-confirm-accept");
    click(visual, "peer-confirm-project-p1");
    click(visual, "peer-confirm-mono-m1");
    // Back to read-only: the switch goes and its choice with it.
    click(visual, "settings-peer-confirm-permission-read");
    assert!(!drawn(visual, "peer-confirm-accept"));
    click(visual, "settings-peer-confirm-permission-control");
    click(visual, "peer-confirm-ok");
    assert_eq!(
        events(&window, visual),
        [format!(
            "peer-confirm:{PEER_FP}:Control:[\"p1\"]:[\"m1\"]:false"
        )]
    );
    // Once more, keeping the switch on this time.
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            pending: vec![waiting()],
            ..Default::default()
        },
    );
    click(visual, "peer-confirm-fedcba9876543210");
    click(visual, "settings-peer-confirm-permission-control");
    click(visual, "peer-confirm-accept");
    click(visual, "peer-confirm-project-p1");
    click(visual, "peer-confirm-mono-m1");
    click(visual, "peer-confirm-ok");
    assert_eq!(
        events(&window, visual).last().unwrap(),
        &format!("peer-confirm:{PEER_FP}:Control:[\"p1\"]:[\"m1\"]:true")
    );
}

#[gpui::test]
fn deny_in_the_dialog_and_on_the_row_emit_deny(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    let peers = PeerStatus {
        flags: on(),
        pending: vec![waiting()],
        ..Default::default()
    };
    show(&window, visual, peers.clone());
    click(visual, "peer-confirm-fedcba9876543210");
    click(visual, "peer-confirm-deny");
    assert_eq!(events(&window, visual), [format!("peer-deny:{PEER_FP}")]);
    assert!(!drawn(visual, "peer-confirm-dialog"));
    // The row is gone at once.
    assert!(!drawn(visual, "peer-pending-fedcba9876543210"));
    show(&window, visual, peers);
    click(visual, "peer-deny-fedcba9876543210");
    assert_eq!(events(&window, visual).len(), 2);
    assert!(!drawn(visual, "peer-pending-fedcba9876543210"));
}

#[gpui::test]
fn change_starts_from_the_row_and_saves_what_is_ticked(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            rows: vec![linked("row-1")],
            ..Default::default()
        },
    );
    click(visual, "peer-change-row-1");
    assert!(drawn(visual, "peer-confirm-dialog"));
    // The dialog compares nothing for a desktop that is already linked.
    assert!(!drawn(visual, "peer-confirm-peer-fp"));
    assert!(drawn(visual, "peer-confirm-accept"));
    // Unticking the only Mono empties the selection: Save does nothing.
    click(visual, "peer-confirm-mono-m1");
    click(visual, "peer-confirm-ok");
    assert!(events(&window, visual).is_empty());
    click(visual, "peer-confirm-mono-m2");
    click(visual, "peer-confirm-ok");
    assert_eq!(
        events(&window, visual),
        ["peer-access:row-1:Control:[\"p1\"]:[\"m2\"]:true:false"]
    );
}

#[gpui::test]
fn revoke_asks_first_and_then_drops_the_row_at_once(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            rows: vec![linked("row-1")],
            ..Default::default()
        },
    );
    click(visual, "peer-revoke-row-1");
    assert!(drawn(visual, "peer-revoke-dialog"));
    assert!(events(&window, visual).is_empty());
    click(visual, "peer-revoke-cancel");
    assert!(!drawn(visual, "peer-revoke-dialog"));
    assert!(drawn(visual, "peer-row-row-1"));
    assert!(events(&window, visual).is_empty());
    click(visual, "peer-revoke-row-1");
    click(visual, "peer-revoke-confirm");
    assert_eq!(events(&window, visual), ["peer-revoke:row-1"]);
    // Gone before the host answers.
    assert!(!drawn(visual, "peer-row-row-1"));
    assert!(!drawn(visual, "peer-revoke-dialog"));
}

#[gpui::test]
fn a_revoked_fingerprint_is_listed_with_allow_again(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            denied: vec![PeerDenyEntry {
                fingerprint: PEER_FP.into(),
                revoked_at: 5,
            }],
            ..Default::default()
        },
    );
    assert!(drawn(visual, "peer-denied-fedcba9876543210"));
    click(visual, "peer-allow-again-fedcba9876543210");
    assert_eq!(
        events(&window, visual),
        [format!("peer-allow-again:{PEER_FP}")]
    );
}

#[gpui::test]
fn a_dialog_closes_when_its_desktop_is_gone_and_escape_closes_it(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    let peers = PeerStatus {
        flags: on(),
        rows: vec![linked("row-1")],
        pending: vec![waiting()],
        ..Default::default()
    };
    show(&window, visual, peers.clone());
    click(visual, "peer-confirm-fedcba9876543210");
    assert!(drawn(visual, "peer-confirm-dialog"));
    // Confirmed or denied elsewhere: the dialog goes with the waiting desktop.
    show(
        &window,
        visual,
        PeerStatus {
            pending: Vec::new(),
            ..peers.clone()
        },
    );
    assert!(!drawn(visual, "peer-confirm-dialog"));
    // Escape closes the innermost dialog.
    click(visual, "peer-change-row-1");
    assert!(drawn(visual, "peer-confirm-dialog"));
    let closed = window
        .update(visual, |preview, _, cx| {
            preview
                .settings
                .update(cx, |view, cx| view.dismiss_mobile(cx))
        })
        .unwrap();
    assert!(closed);
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(!drawn(visual, "peer-confirm-dialog"));
}

#[gpui::test]
fn without_a_host_the_section_is_not_drawn(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    set_web(&window, visual, |ctx| {
        ctx.web = Some(paired());
        ctx.peers = None;
    });
    assert!(!drawn(visual, "peers-header"));
    show(&window, visual, PeerStatus::default());
    assert!(drawn(visual, "peers-header"));
}

#[gpui::test]
fn allow_session_reads_is_off_by_default_persists_through_save_and_is_for_read_only_too(
    cx: &mut TestAppContext,
) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    let mut read_only = linked("row-1");
    read_only.permission = Permission::Read;
    read_only.accept_commands = false;
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            rows: vec![read_only.clone()],
            ..Default::default()
        },
    );
    click(visual, "peer-change-row-1");
    // Drawn for a read-only desktop, with the privacy note, and off.
    assert!(drawn(visual, "peer-confirm-reads"));
    assert!(drawn(visual, "peer-confirm-reads-note"));
    click(visual, "peer-confirm-reads");
    click(visual, "peer-confirm-ok");
    assert_eq!(
        events(&window, visual),
        ["peer-access:row-1:Read:[\"p1\"]:[\"m1\"]:false:true"]
    );
    // A row that already has the grant starts with it on, and Save keeps it.
    read_only.read_sessions = true;
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            rows: vec![read_only],
            ..Default::default()
        },
    );
    click(visual, "peer-change-row-1");
    click(visual, "peer-confirm-ok");
    assert_eq!(
        events(&window, visual).last().unwrap(),
        "peer-access:row-1:Read:[\"p1\"]:[\"m1\"]:false:true"
    );
    // The confirm dialog of a waiting desktop does not offer it: it is set on a linked desktop.
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            pending: vec![waiting()],
            ..Default::default()
        },
    );
    click(visual, "peer-confirm-fedcba9876543210");
    assert!(!drawn(visual, "peer-confirm-reads"));
}

#[gpui::test]
fn a_linked_desktop_shows_online_or_offline_and_follows_the_presence_hint(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    let peers = PeerStatus {
        flags: on(),
        rows: vec![linked("row-1")],
        ..Default::default()
    };
    show(&window, visual, peers.clone());
    assert!(drawn(visual, "peer-offline-row-1"));
    assert!(!drawn(visual, "peer-online-row-1"));
    // The host's presence changed: the page is given the new status and redraws.
    show(
        &window,
        visual,
        PeerStatus {
            online: vec!["PEER-SRV-1".into()],
            ..peers.clone()
        },
    );
    assert!(drawn(visual, "peer-online-row-1"));
    assert!(!drawn(visual, "peer-offline-row-1"));
    show(&window, visual, peers);
    assert!(drawn(visual, "peer-offline-row-1"));
}

const MOVED_FP: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[gpui::test]
fn only_the_pending_dialog_says_nothing_is_carried_over(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            rows: vec![linked("row-1")],
            pending: vec![waiting()],
            ..Default::default()
        },
    );
    click(visual, "peer-confirm-fedcba9876543210");
    assert!(drawn(visual, "peer-confirm-fresh-note"));
    click(visual, "peer-confirm-deny");
    // Change of a linked desktop is not a new link, so it has no such note.
    click(visual, "peer-change-row-1");
    assert!(drawn(visual, "peer-confirm-dialog"));
    assert!(!drawn(visual, "peer-confirm-fresh-note"));
}

#[gpui::test]
fn a_link_moved_to_another_primary_waits_with_nothing_inherited(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    let mut old = linked("row-1");
    old.fingerprint = PEER_FP.into();
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            rows: vec![old],
            ..Default::default()
        },
    );
    assert!(drawn(visual, "peer-row-row-1"));
    // The owner moved the link on the web: the old row is revoked and a new primary waits. The
    // old fingerprint is not offered again.
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            pending: vec![PendingPeer {
                fingerprint: MOVED_FP.into(),
                name: "Laptop".into(),
                server_device_id: "peer-srv-2".into(),
                online: false,
            }],
            ..Default::default()
        },
    );
    assert!(!drawn(visual, "peer-row-row-1"));
    assert!(!drawn(visual, "peer-pending-fedcba9876543210"));
    assert!(drawn(visual, "peer-pending-0123456789abcdef"));
    click(visual, "peer-confirm-0123456789abcdef");
    assert!(drawn(visual, "peer-confirm-fresh-note"));
    // The dialog shows the new primary's fingerprint and this desktop's own.
    let prints = window
        .update(visual, |preview, _, cx| {
            preview.settings.read(cx).peer_dialog_prints()
        })
        .unwrap();
    assert_eq!(prints, Some((MOVED_FP.to_owned(), FP.to_owned())));
    // Read-only and nothing ticked: Confirm stays disabled until the owner picks Monos and projects.
    assert!(!drawn(visual, "peer-confirm-accept"));
    click(visual, "peer-confirm-ok");
    assert!(events(&window, visual).is_empty());
    click(visual, "peer-confirm-project-p1");
    click(visual, "peer-confirm-ok");
    assert!(events(&window, visual).is_empty());
    click(visual, "peer-confirm-mono-m1");
    click(visual, "peer-confirm-ok");
    assert_eq!(
        events(&window, visual),
        [format!(
            "peer-confirm:{MOVED_FP}:Read:[\"p1\"]:[\"m1\"]:false"
        )]
    );
}

// ---- Phase 5: session starts ----

#[gpui::test]
fn the_start_switch_is_off_by_default_separate_from_commands_and_emits_its_own_event(
    cx: &mut TestAppContext,
) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            ..Default::default()
        },
    );
    assert!(drawn(visual, "settings-toggle-desktop-peers-accept-starts"));
    click(visual, "settings-toggle-desktop-peers-accept-starts");
    assert_eq!(events(&window, visual), ["peers-accept-starts:true"]);
    // The commands switch did not move with it.
    click(visual, "settings-toggle-desktop-peers-accept");
    assert_eq!(
        events(&window, visual),
        ["peers-accept-starts:true", "peers-accept:true"]
    );
    // With the feature off the start switch is not drawn at all.
    show(&window, visual, PeerStatus::default());
    assert!(!drawn(
        visual,
        "settings-toggle-desktop-peers-accept-starts"
    ));
}

#[gpui::test]
fn starts_and_creating_monos_need_control_and_starts_and_carry_a_warning(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            pending: vec![waiting()],
            ..Default::default()
        },
    );
    click(visual, "peer-confirm-fedcba9876543210");
    // Read-only offers neither switch.
    assert!(!drawn(visual, "peer-confirm-accept-starts"));
    click(visual, "settings-peer-confirm-permission-control");
    assert!(drawn(visual, "peer-confirm-accept-starts"));
    assert!(drawn(visual, "peer-confirm-starts-warning"));
    // Creating a Mono is offered only once starts are on, with its own warning.
    assert!(!drawn(visual, "peer-confirm-accept-create"));
    click(visual, "peer-confirm-accept-starts");
    assert!(drawn(visual, "peer-confirm-accept-create"));
    assert!(drawn(visual, "peer-confirm-create-warning"));
    click(visual, "peer-confirm-accept-create");
    // Switching starts off takes creating with it.
    click(visual, "peer-confirm-accept-starts");
    assert!(!drawn(visual, "peer-confirm-accept-create"));
    click(visual, "peer-confirm-accept-starts");
    assert!(drawn(visual, "peer-confirm-accept-create"));
    click(visual, "peer-confirm-accept-create");
    click(visual, "peer-confirm-project-p1");
    click(visual, "peer-confirm-mono-m1");
    // Back to read-only drops both.
    click(visual, "settings-peer-confirm-permission-read");
    click(visual, "settings-peer-confirm-permission-control");
    assert!(!drawn(visual, "peer-confirm-accept-create"));
    click(visual, "peer-confirm-ok");
    // Nothing starts or creates unless it was ticked again after the downgrade.
    assert_eq!(
        events(&window, visual),
        [format!(
            "peer-confirm:{PEER_FP}:Control:[\"p1\"]:[\"m1\"]:false"
        )]
    );
    // Once more, ticking both and keeping them.
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            pending: vec![waiting()],
            ..Default::default()
        },
    );
    click(visual, "peer-confirm-fedcba9876543210");
    click(visual, "settings-peer-confirm-permission-control");
    click(visual, "peer-confirm-accept-starts");
    click(visual, "peer-confirm-accept-create");
    click(visual, "peer-confirm-project-p1");
    click(visual, "peer-confirm-mono-m1");
    click(visual, "peer-confirm-ok");
    assert_eq!(
        events(&window, visual).last().unwrap(),
        &format!("peer-confirm:{PEER_FP}:Control:[\"p1\"]:[\"m1\"]:false:starts:create")
    );
}

#[gpui::test]
fn change_shows_the_rows_start_switches_and_a_row_lists_them(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    let mut row = linked("row-1");
    row.accept_starts = true;
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            rows: vec![row],
            ..Default::default()
        },
    );
    click(visual, "peer-change-row-1");
    assert!(drawn(visual, "peer-confirm-accept-starts"));
    assert!(drawn(visual, "peer-confirm-accept-create"));
    click(visual, "peer-confirm-accept-create");
    click(visual, "peer-confirm-ok");
    assert_eq!(
        events(&window, visual),
        ["peer-access:row-1:Control:[\"p1\"]:[\"m1\"]:true:false:starts:create"]
    );
    // Turning starts off in Change is saved as off, which the host answers with a sweep.
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            rows: vec![{
                let mut row = linked("row-1");
                row.accept_starts = true;
                row
            }],
            ..Default::default()
        },
    );
    click(visual, "peer-change-row-1");
    click(visual, "peer-confirm-accept-starts");
    click(visual, "peer-confirm-ok");
    assert_eq!(
        events(&window, visual).last().unwrap(),
        "peer-access:row-1:Control:[\"p1\"]:[\"m1\"]:true:false"
    );
}

// ---- Phase 6: direct sends ----

#[gpui::test]
fn the_direct_switch_is_off_by_default_separate_from_commands_and_starts(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            ..Default::default()
        },
    );
    assert!(drawn(visual, "settings-toggle-desktop-peers-accept-direct"));
    click(visual, "settings-toggle-desktop-peers-accept-direct");
    assert_eq!(events(&window, visual), ["peers-accept-direct:true"]);
    // The commands and starts switches did not move with it.
    click(visual, "settings-toggle-desktop-peers-accept-starts");
    click(visual, "settings-toggle-desktop-peers-accept");
    assert_eq!(
        events(&window, visual),
        [
            "peers-accept-direct:true",
            "peers-accept-starts:true",
            "peers-accept:true"
        ]
    );
    // With the feature off the direct switch is not drawn at all.
    show(&window, visual, PeerStatus::default());
    assert!(!drawn(
        visual,
        "settings-toggle-desktop-peers-accept-direct"
    ));
}

#[gpui::test]
fn direct_sends_need_control_carry_a_warning_and_are_independent_of_starts(
    cx: &mut TestAppContext,
) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            pending: vec![waiting()],
            ..Default::default()
        },
    );
    click(visual, "peer-confirm-fedcba9876543210");
    // Read-only offers no direct switch; Control offers it with its warning.
    assert!(!drawn(visual, "peer-confirm-accept-direct"));
    click(visual, "settings-peer-confirm-permission-control");
    assert!(drawn(visual, "peer-confirm-accept-direct"));
    assert!(drawn(visual, "peer-confirm-direct-warning"));
    // Ticking it does not tick starts, and the other way round.
    click(visual, "peer-confirm-accept-direct");
    click(visual, "peer-confirm-project-p1");
    click(visual, "peer-confirm-mono-m1");
    // Back to read-only drops it, and it stays dropped on returning to control.
    click(visual, "settings-peer-confirm-permission-read");
    click(visual, "settings-peer-confirm-permission-control");
    click(visual, "peer-confirm-ok");
    assert_eq!(
        events(&window, visual),
        [format!(
            "peer-confirm:{PEER_FP}:Control:[\"p1\"]:[\"m1\"]:false"
        )]
    );
    // Once more, keeping it (and no start).
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            pending: vec![waiting()],
            ..Default::default()
        },
    );
    click(visual, "peer-confirm-fedcba9876543210");
    click(visual, "settings-peer-confirm-permission-control");
    click(visual, "peer-confirm-accept-direct");
    click(visual, "peer-confirm-project-p1");
    click(visual, "peer-confirm-mono-m1");
    click(visual, "peer-confirm-ok");
    assert_eq!(
        events(&window, visual).last().unwrap(),
        &format!("peer-confirm:{PEER_FP}:Control:[\"p1\"]:[\"m1\"]:false:direct")
    );
}

#[gpui::test]
fn change_shows_the_rows_direct_switch_and_turning_it_off_is_saved(cx: &mut TestAppContext) {
    let window = preview(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    let mut row = linked("row-1");
    row.accept_direct = true;
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            rows: vec![row],
            ..Default::default()
        },
    );
    click(visual, "peer-change-row-1");
    assert!(drawn(visual, "peer-confirm-accept-direct"));
    click(visual, "peer-confirm-ok");
    assert_eq!(
        events(&window, visual),
        ["peer-access:row-1:Control:[\"p1\"]:[\"m1\"]:true:false:direct"]
    );
    // Turning it off in Change is saved as off, which the host answers with a sweep.
    let mut row = linked("row-1");
    row.accept_direct = true;
    show(
        &window,
        visual,
        PeerStatus {
            flags: on(),
            rows: vec![row],
            ..Default::default()
        },
    );
    click(visual, "peer-change-row-1");
    click(visual, "peer-confirm-accept-direct");
    click(visual, "peer-confirm-ok");
    assert_eq!(
        events(&window, visual).last().unwrap(),
        "peer-access:row-1:Control:[\"p1\"]:[\"m1\"]:true:false"
    );
}
