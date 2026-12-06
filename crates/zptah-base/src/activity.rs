//! Direct presentation port of AgentTranscript's ActivityPhaseGroup and PhaseStep.
use gpui::{
    AnyElement, App, Bounds, ContentMask, Context, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Render, StyledText, Window, point, prelude::*,
};
use monocode_core::tool::{ToolCall, ToolState};
use std::collections::HashSet;

thread_local! {
    /// Renders of any `ShimmerView`, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub static SHIMMER_RENDERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The shimmer views that are alive, by the view that draws them, the call
/// site and the row's slot. A view the clock ticks must outlive the frame that made
/// it, and a cached row that is not built again cannot hold it, so they live
/// here and are dropped once nothing has asked for them for a while.
#[derive(Default)]
struct Hub {
    live: std::collections::HashMap<HubKey, (gpui::Entity<ShimmerView>, std::time::Instant)>,
}
type HubKey = (gpui::EntityId, &'static std::panic::Location<'static>, u64);
impl gpui::Global for Hub {}
/// How long an unused shimmer view is kept.
const HUB_KEEP: std::time::Duration = std::time::Duration::from_secs(5);

/// Shade a fixed glyph layout. Animated StyledText highlights change font-run
/// boundaries (and kerning/ligatures) as neighboring colors become equal.
///
/// The sweep lives in its own view: the clock's ticks notify the view being
/// drawn, so a shimmer drawn straight into a transcript would make every tick
/// build the whole transcript again. As a view of its own, a tick builds this
/// text, and the cached rows around it are reused. `owner` is the view whose
/// render asks for it, `slot` tells its rows apart and `elapsed` is where the
/// sweep stands the first time.
#[track_caller]
pub fn shimmer(
    text: String,
    elapsed: f32,
    owner: gpui::EntityId,
    slot: impl std::hash::Hash,
    cx: &mut App,
) -> AnyElement {
    let site = std::panic::Location::caller();
    let now = std::time::Instant::now();
    let hub = cx.default_global::<Hub>();
    if hub.live.len() > 32 {
        hub.live
            .retain(|_, (_, used)| now.duration_since(*used) < HUB_KEEP);
    }
    // One view per slot: a row's label may change ("Working 12s", then 13s),
    // and two rows of one call site never share a view.
    let slot = {
        use std::hash::Hasher;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        slot.hash(&mut hasher);
        hasher.finish()
    };
    if let Some((view, used)) = hub.live.get_mut(&(owner, site, slot)) {
        *used = now;
        let view = view.clone();
        view.update(cx, |view, _| view.text = text);
        return gpui::AnyView::from(view).into_any_element();
    }
    let view = cx.new(|_| ShimmerView {
        text: text.clone(),
        base: elapsed,
        born: now,
    });
    cx.global_mut::<Hub>()
        .live
        .insert((owner, site, slot), (view.clone(), now));
    gpui::AnyView::from(view).into_any_element()
}

/// The text of every live shimmer view, sorted, for tests.
#[cfg(any(test, feature = "test-support"))]
pub fn live_texts(cx: &App) -> Vec<String> {
    let mut texts: Vec<String> = cx
        .try_global::<Hub>()
        .map(|hub| {
            hub.live
                .values()
                .map(|(view, _)| view.read(cx).text.clone())
                .collect()
        })
        .unwrap_or_default();
    texts.sort();
    texts
}

struct ShimmerView {
    text: String,
    /// Seconds into the sweep when this view was made.
    base: f32,
    born: std::time::Instant,
}
impl Render for ShimmerView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        #[cfg(any(test, feature = "test-support"))]
        SHIMMER_RENDERS.with(|c| c.set(c.get() + 1));
        Shimmer {
            text: StyledText::new(self.text.clone()),
            elapsed: self.base + self.born.elapsed().as_secs_f32(),
        }
    }
}

struct Shimmer {
    text: StyledText,
    elapsed: f32,
}
impl IntoElement for Shimmer {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for Shimmer {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.text.request_layout(None, None, window, cx)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // The sweep repaints its whole transcript, so it runs at 15fps.
        crate::pulse::request(crate::pulse::Rate::Half, window, cx);
        self.text.prepaint(None, None, bounds, state, window, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        let layout = self.text.layout();
        let line_height = layout.line_height();
        // Both callers use a single truncated line; retain StyledText's layout
        // so overflow, font fallback and the plain-text geometry stay identical.
        let lines = layout.line_layouts();
        window.paint_layer(bounds, |window| {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                for wrapped in &lines {
                    let line = &wrapped.unwrapped_layout;
                    let baseline = (line_height - line.ascent - line.descent) / 2. + line.ascent;
                    let width = f32::from(line.width).max(1.);
                    let center = -0.25 + (self.elapsed / 1.6).fract() * 1.5;
                    for run in &line.runs {
                        for glyph in &run.glyphs {
                            let x = f32::from(glyph.position.x + line.font_size * 0.25) / width;
                            let sweep = (1. - (x - center).abs() / (2. / 7.)).max(0.);
                            let origin = bounds.origin
                                + point(glyph.position.x, baseline + glyph.position.y);
                            if glyph.is_emoji {
                                let _ = window.paint_emoji(
                                    origin,
                                    run.font_id,
                                    glyph.id,
                                    line.font_size,
                                );
                            } else {
                                let _ = window.paint_glyph(
                                    origin,
                                    run.font_id,
                                    glyph.id,
                                    line.font_size,
                                    crate::theme::content(0.4 + 0.6 * sweep),
                                );
                            }
                        }
                    }
                }
            });
        });
    }
}

/// A work icon by name. `monocode` is the app's own logo, for its tools.
pub fn glyph(name: &'static str, side: f32) -> gpui::Div {
    if name == "monocode" {
        return gpui::div()
            .size(gpui::px(side))
            .flex_shrink_0()
            .child(gpui::img("monocode.png").size(gpui::px(side)));
    }
    gpui::div()
        .size(gpui::px(side))
        .flex_shrink_0()
        .child(crate::theme::icon(name, side))
}
pub fn file_icon(path: &str, side: f32) -> AnyElement {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    crate::file_icons::file_type_icon(name, false, false, side)
}
pub fn summary(tools: &[ToolCall], live: bool) -> (String, &'static str) {
    let mut order = Vec::new();
    let mut reads = HashSet::new();
    let mut edits = HashSet::new();
    let mut searches = 0;
    let mut read_calls = 0;
    let mut edit_calls = 0;
    let mut commands = 0;
    let mut agents = 0;
    let mut failed_agents = 0;
    let mut others = 0;
    let mut charts = 0;
    let mut chart_steps = 0;
    let mut current = "think";
    for tool in tools {
        let (action, target) = tool.summary();
        let visual = tool.visual_step();
        let kind = match action.as_str() {
            _ if visual.is_some() => "visual",
            "Read" | "List" | "Search" | "Find" => "research",
            "Edit" | "Write" => "edit",
            "Run" => "run",
            "Agent" => "agent",
            _ => "other",
        };
        if !order.contains(&kind) {
            order.push(kind);
        }
        if live {
            current = kind;
        }
        if let Some(step) = visual {
            chart_steps += 1;
            if step == monocode_core::tool::VisualStep::Show {
                charts += 1;
            }
            continue;
        }
        match action.as_str() {
            "Read" => {
                read_calls += 1;
                reads.insert(target);
            }
            "Edit" | "Write" => {
                edit_calls += 1;
                edits.insert(target);
            }
            "Search" | "Find" | "List" => searches += 1,
            "Run" => commands += 1,
            "Agent" => {
                agents += 1;
                if matches!(tool.state, ToolState::Failed | ToolState::Cancelled) {
                    failed_agents += 1;
                }
            }
            _ => others += 1,
        }
    }
    if failed_agents > 0 {
        return (
            if failed_agents == 1 {
                "Subagent failed".into()
            } else {
                format!("{failed_agents} subagents failed")
            },
            "bot",
        );
    }
    let file_label = |paths: &HashSet<String>| {
        if paths.len() == 1 {
            paths
                .iter()
                .next()
                .unwrap()
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_owned()
        } else {
            format!("{} files", paths.len())
        }
    };
    let title = order
        .iter()
        .map(|kind| {
            let live = *kind == current;
            match *kind {
                "research" if searches > 0 && !reads.is_empty() => if live {
                    "Exploring the project"
                } else {
                    "Explored the project"
                }
                .into(),
                "research" if !reads.is_empty() => format!(
                    "{} {}",
                    if live { "Reading" } else { "Read" },
                    file_label(&reads)
                ),
                "research" => if live {
                    "Searching the project"
                } else {
                    "Searched the project"
                }
                .into(),
                "edit" => format!(
                    "{} {}",
                    if live { "Editing" } else { "Edited" },
                    file_label(&edits)
                ),
                "run" => format!(
                    "{} {}",
                    if live { "Running" } else { "Ran" },
                    if commands == 1 {
                        "a command".into()
                    } else {
                        format!("{commands} commands")
                    }
                ),
                "visual" if charts == 0 => if live {
                    "Planning a chart"
                } else {
                    "Planned a chart"
                }
                .into(),
                "visual" => format!(
                    "{} {}",
                    if live { "Drawing" } else { "Drew" },
                    if charts == 1 {
                        "a chart".into()
                    } else {
                        format!("{charts} charts")
                    }
                ),
                "agent" => format!(
                    "{} {}",
                    if live { "Running" } else { "Ran" },
                    if agents == 1 {
                        "a subagent".into()
                    } else {
                        format!("{agents} subagents")
                    }
                ),
                _ => format!(
                    "{} {}",
                    if live { "Running" } else { "Ran" },
                    if others == 1 {
                        "a tool".into()
                    } else {
                        format!("{others} tools")
                    }
                ),
            }
        })
        .collect::<Vec<String>>()
        .join(" · ");
    // React breaks equal call counts towards edit, run, agent, then research.
    let mut dominant = "terminal";
    let mut most = 0;
    for (count, icon) in [
        (edit_calls, "pencil-line"),
        (commands, "terminal"),
        (agents, "bot"),
        (read_calls + searches, "search"),
        (others, "terminal"),
        (chart_steps, "monocode"),
    ] {
        if count > most {
            most = count;
            dominant = icon;
        }
    }
    (title, dominant)
}
/// CSS .zen-phase-step: left 6px spine, 8px quarter curve, 20px content inset.
pub fn rail(last: bool) -> impl IntoElement {
    rail_branch(last, true)
}
pub(crate) fn rail_branch(last: bool, branch: bool) -> impl IntoElement {
    rail_branch_at(last, branch, 0.)
}
/// The same rail for a step whose content sits `offset` lower, as the
/// sidebar's `.orchestration-tree-step` does with its 2px padding.
pub(crate) fn rail_branch_at(last: bool, branch: bool, offset: f32) -> impl IntoElement {
    rail_branch_tinted(last, branch, offset, None)
}
/// `rail_branch_at` drawn in `tint` instead of the default rail color.
pub fn rail_branch_tinted(
    last: bool,
    branch: bool,
    offset: f32,
    tint: Option<gpui::Hsla>,
) -> gpui::Div {
    rail_from(6., last, branch, offset, tint)
}
/// The rail under a work phase's tile, dropping from the tile's centre.
pub fn tile_rail(last: bool) -> impl IntoElement {
    rail_from(TILE_RAIL_X, last, true, 0., None)
}
/// Where a 1px line under an activity tile starts so it is centred on the
/// tile: half a pixel either side of its middle, which lands on whole device
/// pixels on a 2x screen.
pub const TILE_RAIL_X: f32 = crate::tab_tile::ACTIVITY_TILE.w / 2. - 0.5;
/// [`tile_rail`] for a step that may not branch off it.
pub fn tile_rail_branch(last: bool, branch: bool) -> impl IntoElement {
    rail_from(TILE_RAIL_X, last, branch, 0., None)
}
/// Children of a [`tile_rail`] start where the group's title does: past the
/// tile and its gap.
pub const TILE_RAIL_INDENT: f32 = crate::tab_tile::ACTIVITY_TILE.w + 8.;
fn rail_from(
    left: f32,
    last: bool,
    branch: bool,
    offset: f32,
    tint: Option<gpui::Hsla>,
) -> gpui::Div {
    let color = tint.unwrap_or_else(crate::theme::rail_color);
    gpui::div()
        .absolute()
        .top_0()
        .left(gpui::px(left))
        .w(gpui::px(9.))
        .h_full()
        .child(
            gpui::div()
                .absolute()
                .top_0()
                .left_0()
                .w(gpui::px(1.))
                .map(|d| {
                    if last {
                        d.h(gpui::px(7. + offset))
                    } else {
                        d.h_full()
                    }
                })
                .bg(color),
        )
        .when(branch, |d| {
            d.child(
                gpui::svg()
                    .path("tool-branch")
                    .absolute()
                    .left_0()
                    .top(gpui::px(6. + offset))
                    .size(gpui::px(9.))
                    .text_color(color),
            )
        })
}

#[cfg(test)]
mod shimmer_tests {
    use super::*;
    use gpui::{Context, Render, TestAppContext, canvas, div, px};
    use std::{cell::RefCell, rc::Rc};

    struct Preview {
        elapsed: f32,
        geometry: Rc<RefCell<Option<(Pixels, String)>>>,
    }
    impl Render for Preview {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let elapsed = self.elapsed;
            let geometry = self.geometry.clone();
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .truncate()
                .child(
                    canvas(
                        move |_, window, cx| {
                            let text = "GPT-6.1-Sol working for 29s · office AV café 漢字";
                            let shimmer = Shimmer {
                                text: StyledText::new(text),
                                elapsed,
                            };
                            let layout = shimmer.text.layout().clone();
                            let mut shimmer = shimmer.into_any_element();
                            let available = gpui::size(
                                gpui::AvailableSpace::Definite(px(220.)),
                                gpui::AvailableSpace::MinContent,
                            );
                            let measured = shimmer.layout_as_root(available, window, cx);
                            let plain = StyledText::new(text);
                            let plain_layout = plain.layout().clone();
                            let plain = plain
                                .into_any_element()
                                .layout_as_root(available, window, cx);
                            assert_eq!(measured, plain);
                            let glyphs = |layout: &gpui::TextLayout| {
                                layout
                                    .line_layouts()
                                    .iter()
                                    .map(|line| format!("{:?}", line.unwrapped_layout.runs))
                                    .collect::<String>()
                            };
                            assert_eq!(glyphs(&layout), glyphs(&plain_layout));
                            *geometry.borrow_mut() = Some((measured.width, glyphs(&layout)));
                        },
                        |_, _, _, _| {},
                    )
                    .w_full()
                    .h(px(20.)),
                )
        }
    }
    #[gpui::test]
    fn sweep_preserves_plain_text_kerning_ligatures_and_glyph_positions(cx: &mut TestAppContext) {
        let geometry = Rc::new(RefCell::new(None));
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|_| Preview {
                    elapsed: 0.,
                    geometry: geometry.clone(),
                })
            })
            .unwrap()
        });
        let mut first = None;
        for elapsed in [0., 0.2, 0.6, 1., 1.59, 1.6] {
            window
                .update(cx, |view, _, cx| {
                    view.elapsed = elapsed;
                    cx.notify();
                })
                .unwrap();
            cx.refresh().unwrap();
            cx.run_until_parked();
            let current = geometry.borrow().clone().expect("shimmer was measured");
            if let Some(first) = &first {
                assert_eq!(first, &current);
            } else {
                first = Some(current);
            }
        }
    }
}
