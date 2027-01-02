import ActivityKit
import Foundation
import ZptahShared

/// The system's Live Activities, so tests can stand in for them.
@MainActor
protocol ActivityHost {
    var current: [(id: String, turn: TurnActivity, state: TurnActivity.State)] { get }
    func start(_ turn: TurnActivity, _ state: TurnActivity.State, staleAt: Date)
    func update(_ id: String, _ state: TurnActivity.State, staleAt: Date)
    /// `dismissAt` nil takes it away now.
    func end(_ id: String, _ state: TurnActivity.State, dismissAt: Date?)
    func endAll()
    /// Takes away at once every activity that matches, ended ones that still show too.
    func dismiss(_ matches: (TurnActivity) -> Bool)
}

struct SystemActivities: ActivityHost {
    var current: [(id: String, turn: TurnActivity, state: TurnActivity.State)] {
        Activity<TurnActivityAttributes>.activities.filter { $0.activityState == .active || $0.activityState == .stale }.map { ($0.id, $0.attributes.turn, $0.content.state) }
    }

    func start(_ turn: TurnActivity, _ state: TurnActivity.State, staleAt: Date) {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { return }
        // No push token is asked for: there is no sender, so only the running app updates it.
        _ = try? Activity.request(attributes: TurnActivityAttributes(turn), content: .init(state: state, staleDate: staleAt), pushType: nil)
    }

    private func activity(_ id: String) -> Activity<TurnActivityAttributes>? { Activity<TurnActivityAttributes>.activities.first { $0.id == id } }

    func update(_ id: String, _ state: TurnActivity.State, staleAt: Date) {
        guard let activity = activity(id) else { return }
        Task { await activity.update(.init(state: state, staleDate: staleAt)) }
    }

    func end(_ id: String, _ state: TurnActivity.State, dismissAt: Date?) {
        guard let activity = activity(id) else { return }
        Task { await activity.end(.init(state: state, staleDate: nil), dismissalPolicy: dismissAt.map { .after($0) } ?? .immediate) }
    }

    func dismiss(_ matches: (TurnActivity) -> Bool) {
        for activity in Activity<TurnActivityAttributes>.activities where matches(activity.attributes.turn) {
            Task { await activity.end(nil, dismissalPolicy: .immediate) }
        }
    }

    func endAll() {
        for activity in Activity<TurnActivityAttributes>.activities {
            Task { await activity.end(nil, dismissalPolicy: .immediate) }
        }
    }
}

/// The Live Activities of turns started on this phone. They follow the list the running app reads; when the app is
/// suspended they go stale and say so.
@MainActor
final class LiveActivities {
    var host: any ActivityHost = SystemActivities()
    var clock: () -> Date = { Date() }
    private var sawBusy: Set<String> = []
    /// How long a state counts as current: a few polls.
    private static let fresh: TimeInterval = 90

    private var staleAt: Date { clock().addingTimeInterval(Self.fresh) }

    /// A turn was started from this phone.
    func start(_ turn: TurnActivity) {
        let state = TurnActivity.State(phase: .running, line: nil, startedAt: clock().timeIntervalSince1970)
        // One per chat.
        for running in host.current where running.turn.desktopId == turn.desktopId && running.turn.chatId == turn.chatId {
            host.end(running.id, running.state, dismissAt: nil)
        }
        host.start(turn, state, staleAt: staleAt)
    }

    /// `questions` holds the question of each waiting chat that asks one.
    func follow(desktopId: String, sessions: [SessionCard], questions: [String: String]) {
        for running in host.current where running.turn.desktopId == desktopId {
            guard let session = sessions.first(where: { $0.id == running.turn.chatId }) else {
                // Archived or deleted: nothing more to say.
                host.end(running.id, running.state, dismissAt: nil)
                continue
            }
            if session.busy { sawBusy.insert(running.id) }
            guard let next = TurnProgress.next(running.state, busy: session.busy, waiting: session.waiting != nil,
                                               question: questions[session.id], sawBusy: sawBusy.contains(running.id), now: clock()) else { continue }
            if next.phase == .finished {
                sawBusy.remove(running.id)
                host.end(running.id, next, dismissAt: clock().addingTimeInterval(TurnProgress.finishedStays))
            } else {
                // Also when nothing changed: it keeps the activity from going stale.
                host.update(running.id, next, staleAt: staleAt)
            }
        }
    }

    func endAll() {
        sawBusy = []
        host.endAll()
    }
}
