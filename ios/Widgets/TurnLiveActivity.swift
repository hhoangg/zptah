import ActivityKit
import SwiftUI
import WidgetKit
import ZptahShared
import ZptahUI

/// S273 to S281. It only shows and links: nothing on the lock screen or in the island answers anything.
struct TurnLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: TurnActivityAttributes.self) { context in
            parts(context).lockScreen
                // The tint alone is not always applied, so the card is painted too.
                .background(Color(hex: 0x2A2A2A))
                .activityBackgroundTint(Color(hex: 0x2A2A2A))
                .activitySystemActionForegroundColor(Tone.text)
                .widgetURL(context.attributes.turn.link(.open))
        } dynamicIsland: { context in
            let parts = parts(context)
            return DynamicIsland {
                // One row for the header, under the camera: split into the side regions the time wraps and the mark
                // sits above the words.
                DynamicIslandExpandedRegion(.center) {
                    HStack(spacing: 12) {
                        parts.mark.frame(width: 30, height: 30)
                        parts.heading.frame(maxWidth: .infinity, alignment: .leading)
                        parts.time.frame(maxWidth: 62, alignment: .trailing)
                    }
                    .foregroundStyle(Tone.text)
                    .padding(.horizontal, 4)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    // iOS cuts the island off at 160 points; more spacing than this cuts the buttons.
                    VStack(spacing: 6) {
                        parts.status
                        parts.buttons
                    }
                    .foregroundStyle(Tone.text)
                    .padding(.horizontal, 4)
                }
            } compactLeading: {
                parts.mark.frame(width: 20, height: 20)
            } compactTrailing: {
                parts.word
            } minimal: {
                parts.minimal
            }
            .widgetURL(context.attributes.turn.link(.open))
            .keylineTint(context.state.phase.tint)
        }
    }

    private func parts(_ context: ActivityViewContext<TurnActivityAttributes>) -> TurnActivityParts {
        TurnActivityParts(turn: context.attributes.turn, state: context.state, stale: context.isStale, hide: SharedState().hideWhileLocked,
                          namesOff: !Kept.read().options.namesAndText)
    }
}
