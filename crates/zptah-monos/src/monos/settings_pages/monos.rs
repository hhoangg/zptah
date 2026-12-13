use crate::settings_pages::{EMOJI_LIBRARY, PageHost, icon_action, note};
use crate::theme::*;
use gpui::{AnyElement, SharedString, div, prelude::*, px};
use monocode_core::mono::ChatType;
use std::rc::Rc;

/// The shared emoji library, below the list of Monos.
fn emoji_library_section(host: &dyn PageHost) -> Option<AnyElement> {
    let view = host.emoji_library()?;
    let flash = host.flashing(Some(EMOJI_LIBRARY));
    Some(
        div()
            .id("settings-emoji-library")
            .debug_selector(|| "settings-emoji-library".into())
            .relative()
            .pt_8()
            .child(
                // The probe sits on the title row, so a reveal scrolls to the title and
                // the Packs card below it, not to the middle of the tall section.
                div()
                    .id("settings-emoji-title")
                    .debug_selector(|| "settings-emoji-title".into())
                    .relative()
                    .pb(px(10.))
                    .child(host.reveal_probe(EMOJI_LIBRARY))
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(19.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if flash { accent_color() } else { content(1.) })
                            .child("Emoji"),
                    ),
            )
            .child(view)
            .into_any_element(),
    )
}

pub(super) fn monos_page(host: &mut dyn PageHost) -> Vec<AnyElement> {
    let p = host.prefs().clone();
    let monos_enabled = host.toggle(
        "monos-enabled",
        "Show monos".into(),
        p.monos,
        false,
        Rc::new(|ctl, on| ctl.update(&|p| p.monos = on)),
    );
    let rail_pinned = host.toggle(
        "rail-monos-pinned",
        "Pin monos to the icon rail".into(),
        p.rail_monos_pinned,
        !p.monos,
        Rc::new(|ctl, on| ctl.update(&|p| p.rail_monos_pinned = on)),
    );
    let chat_type = host.select(
        "mono-new-chat-type",
        "Chat type for new Monos",
        match p.mono_new_chat_type {
            ChatType::Single => "single",
            ChatType::Threads => "threads",
        },
        vec![
            ("single".into(), "Single".into(), None),
            ("threads".into(), "Threads".into(), None),
        ],
        Some(192.),
        Rc::new(|ctl, value| {
            let chat_type = match value.as_str() {
                "single" => ChatType::Single,
                "threads" => ChatType::Threads,
                _ => return,
            };
            ctl.update(&|p| p.mono_new_chat_type = chat_type);
        }),
    );
    let mut rows=vec![
            host.row(Some("monos-enabled"),true,"Show monos".into_any_element(),Some("Agents of your own on the project rail. Each works on the projects you give it, remembers what matters and picks up habits it runs on its own. Turn this off to hide them.".into()),vec![monos_enabled]),
            host.row(Some("rail-monos-pinned"),false,"Pin monos to the icon rail".into_any_element(),Some("When the project rail is collapsed to icons, show each Mono at the top of the rail, above a divider, instead of inside the project picker.".into()),vec![rail_pinned]),
            host.row(Some("mono-new-chat-type"),false,"Chat type for new Monos".into_any_element(),Some("Applies to Monos you create or clone from now on. A Mono's chat type cannot be changed later.".into()),vec![chat_type])];
    if cfg!(target_os = "macos") {
        let menu_bar = host.toggle(
            "mono-menu-bar-icon",
            "Menu bar icon".into(),
            p.mono_menu_bar_icon,
            false,
            Rc::new(|ctl, on| ctl.update(&|p| p.mono_menu_bar_icon = on)),
        );
        rows.push(host.row(Some("mono-menu-bar-icon"),false,"Menu bar icon".into_any_element(),Some("Chat with a Mono or open the quick composer from the macOS menu bar. Turn this off to hide the icon.".into()),vec![menu_bar]));
    }
    let mut roster = Vec::new();
    for (ix, mono) in host.monos().to_vec().into_iter().enumerate() {
        let show_id = mono.id.clone();
        let show = mono.show;
        let folders = mono.folders;
        let description = match mono.projects.split_last() {
            None => "No projects yet".to_owned(),
            Some((last, [])) => format!("Works on {last}"),
            Some((last, others)) => format!("Works on {} and {last}", others.join(", ")),
        };
        let label = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .debug_selector(|| "settings-mono-mascot".into())
                    .size(px(16.))
                    .flex_shrink_0()
                    .child(crate::avatar::avatar(
                        &mono.mascot,
                        mono.color,
                        "idle",
                        16.,
                        true,
                    )),
            )
            .child(
                div()
                    .debug_selector(|| "settings-mono-name".into())
                    .min_w_0()
                    .truncate()
                    .child(mono.name.clone()),
            );
        let reset = mono.clone();
        let sidebar_switch = host.toggle(
            "mono-sidebar-show",
            format!("Show sessions started by {} in sidebar", mono.name).into(),
            show,
            false,
            Rc::new(move |ctl, on| ctl.mono_sidebar(show_id.clone(), on, folders)),
        );
        let reset_click = host.click(Rc::new(move |ctl, window| {
            ctl.reset_mono(reset.clone(), window)
        }));
        let controls = vec![
            div()
                .text_size(px(12.))
                .line_height(px(20.))
                .text_color(content(0.5))
                .child("Show Mono spawned session on the sidebar")
                .into_any_element(),
            div()
                .debug_selector(|| "settings-mono-sidebar-switch".into())
                .flex_shrink_0()
                .child(sidebar_switch)
                .into_any_element(),
            icon_action(
                "reset-mono",
                format!("Reset {} to defaults", mono.name),
                "rotate-ccw",
                28.,
                14.,
                0.4,
                false,
            )
            .debug_selector(|| "settings-mono-reset".into())
            .on_click(reset_click)
            .into_any_element(),
        ];
        roster.push(
            div()
                .id(SharedString::from(format!("settings-mono-{}", mono.id)))
                .child(host.row(
                    None,
                    ix == 0,
                    label.into_any_element(),
                    Some(description.into()),
                    controls,
                ))
                .into_any_element(),
        );
    }
    if roster.is_empty() {
        roster.push(note("No monos yet."));
    }
    let mut page = vec![host.group(None,true,"Monos".into_any_element(),None,None,rows),host.group(Some("mono-list"),false,"Your monos".into_any_element(),Some("Show or hide sessions started by each Mono. Hidden sessions remain available from the Mono's chat.".into()),None,roster)];
    page.extend(emoji_library_section(host));
    // The Agent Dock card closes the page, where the dock exists: the emoji library keeps its
    // place under the list of Monos, which "Manage emoji library" scrolls to.
    if crate::agent_dock::settings_page::shown() {
        page.push(crate::agent_dock::settings_page::agent_dock_card(host));
    }
    page
}
