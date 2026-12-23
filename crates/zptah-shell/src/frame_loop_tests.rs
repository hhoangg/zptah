//! Tests for the vendored `gpui::FrameLoop` state machine that decides when a
//! window's display link runs (see `vendor/gpui-pre/src/frame_loop.rs`).

#[cfg(test)]
mod tests {
    use gpui::{FrameLoop, LinkAction};

    fn running() -> FrameLoop {
        let frames = FrameLoop::default();
        frames.link_started();
        frames
    }

    #[test]
    fn demand_stays_open_until_a_frame_answers_it() {
        let demand = FrameLoop::default();
        assert!(demand.is_answered(demand.raised()));

        demand.raise();
        assert!(!demand.is_answered(demand.raised()));

        let before_frame = demand.raised();
        demand.raise();
        demand.answer(before_frame);
        assert!(!demand.is_answered(demand.raised()));

        demand.answer(demand.raised());
        assert!(demand.is_answered(demand.raised()));
    }

    #[test]
    fn running_link_stops_after_an_answered_demand() {
        let frames = running();
        assert_eq!(frames.raise(), LinkAction::None);
        let raised = frames.raised();
        assert_eq!(frames.finish_frame(raised), LinkAction::Stop);
        assert!(frames.is_answered(frames.raised()));
    }

    #[test]
    fn idle_running_link_stops_on_its_first_tick() {
        // Started for a reason other than demand, such as becoming visible.
        let frames = running();
        let raised = frames.raised();
        assert_eq!(frames.finish_frame(raised), LinkAction::Stop);
    }

    #[test]
    fn stopped_link_is_not_stopped_again() {
        let frames = FrameLoop::default();
        let raised = frames.raised();
        assert_eq!(frames.finish_frame(raised), LinkAction::None);
    }

    #[test]
    fn demand_while_stopped_asks_for_a_start_once() {
        let frames = FrameLoop::default();
        assert_eq!(frames.raise(), LinkAction::Start);
        assert_eq!(frames.raise(), LinkAction::None);
        assert_eq!(frames.raise(), LinkAction::None);
    }

    #[test]
    fn a_failed_start_is_asked_for_again() {
        let frames = FrameLoop::default();
        assert_eq!(frames.raise(), LinkAction::Start);
        frames.start_failed();
        assert_eq!(frames.raise(), LinkAction::Start);
    }

    #[test]
    fn start_failed_does_not_stop_a_running_link() {
        let frames = running();
        frames.start_failed();
        assert_eq!(frames.raise(), LinkAction::None);
        assert_eq!(frames.finish_frame(frames.raised()), LinkAction::Stop);
    }

    #[test]
    fn a_requested_start_that_succeeds_is_running() {
        let frames = FrameLoop::default();
        assert_eq!(frames.raise(), LinkAction::Start);
        frames.link_started();
        assert_eq!(frames.raise(), LinkAction::None);
        assert_eq!(frames.finish_frame(frames.raised()), LinkAction::Stop);
        assert_eq!(frames.raise(), LinkAction::Start);
    }

    #[test]
    fn continuous_demand_never_stops_the_link() {
        let frames = running();
        frames.raise();
        for _ in 0..1000 {
            let raised = frames.raised();
            // The frame asks for the next one, as an animation does.
            frames.raise();
            assert_eq!(frames.finish_frame(raised), LinkAction::None);
        }
        assert!(!frames.is_answered(frames.raised()));
    }

    #[test]
    fn demand_during_a_frame_keeps_the_link_running() {
        let frames = running();
        frames.raise();
        let raised = frames.raised();
        frames.raise();
        assert_eq!(frames.finish_frame(raised), LinkAction::None);
        // The next frame answers it and the link stops.
        assert_eq!(frames.finish_frame(frames.raised()), LinkAction::Stop);
    }

    #[test]
    fn demand_after_the_stop_restarts_the_link() {
        let frames = running();
        assert_eq!(frames.finish_frame(frames.raised()), LinkAction::Stop);
        assert_eq!(frames.raise(), LinkAction::Start);
        frames.link_started();
        assert_eq!(frames.finish_frame(frames.raised()), LinkAction::Stop);
    }

    #[test]
    fn frames_not_delivered_by_the_link_never_stop_it() {
        let frames = running();
        frames.raise();
        frames.answer(frames.raised());
        assert!(frames.is_answered(frames.raised()));
        assert_eq!(frames.raise(), LinkAction::None);
    }

    #[test]
    fn external_stop_and_start_are_tracked() {
        let frames = running();
        frames.link_stopped();
        assert_eq!(frames.raise(), LinkAction::Start);
        frames.link_stopped();
        assert_eq!(frames.raise(), LinkAction::Start);
        frames.link_started();
        frames.link_started();
        assert_eq!(frames.raise(), LinkAction::None);
    }

    #[test]
    fn clones_share_state() {
        let frames = FrameLoop::default();
        let waker = frames.clone();
        assert_eq!(waker.raise(), LinkAction::Start);
        assert!(!frames.is_answered(frames.raised()));
    }
}
