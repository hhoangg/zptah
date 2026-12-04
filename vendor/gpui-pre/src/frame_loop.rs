//! Local patch (zptah): the decision of when a platform's vsync source must
//! run for a window, as a pure state machine with no platform types.
//!
//! GPUI asks a platform for a frame only when a window turns dirty or still
//! needs frames after drawing one (see `Window::on_next_frame` and the
//! request-frame callback). A vsync source that ticks every refresh while
//! nothing is dirty only wakes the main thread to find nothing to draw. The
//! macOS window uses [`FrameLoop`] to run its display link only while a frame
//! demand is open: the link stops once a delivered frame has answered every
//! demand, and restarts from the next one.
//!
//! All methods take `&self` and are cheap, so a `FrameLoop` can be cloned into
//! the window's frame waker. Every decision is made under one lock, so a demand
//! raised while a frame is being answered either keeps the link running or is
//! told to start it again, never neither.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// What the platform must do with its vsync source after a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkAction {
    /// Leave the vsync source as it is.
    None,
    /// Start the vsync source. Starting an already running source must be a no-op.
    Start,
    /// Stop the vsync source: every demand has been answered.
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkState {
    /// The vsync source is not delivering frames.
    Stopped,
    /// A demand asked for a start that has not succeeded yet. Further demands
    /// do not ask again until it succeeds or fails.
    StartRequested,
    /// The vsync source is delivering frames.
    Running,
}

#[derive(Debug)]
struct Inner {
    raised: u64,
    answered: u64,
    link: LinkState,
}

/// Frames GPUI has asked for, how many a delivered frame has answered, and
/// whether the vsync source should be running to deliver them.
///
/// The platform reports what it really did through [`FrameLoop::link_started`],
/// [`FrameLoop::link_stopped`] and [`FrameLoop::start_failed`], because a
/// window can also be subscribed or unsubscribed for reasons that have nothing
/// to do with demand, such as occlusion.
#[derive(Clone, Debug)]
pub struct FrameLoop {
    inner: Arc<Mutex<Inner>>,
}

impl Default for FrameLoop {
    fn default() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                raised: 0,
                answered: 0,
                link: LinkState::Stopped,
            })),
        }
    }
}

impl FrameLoop {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records a new demand for a frame. Returns [`LinkAction::Start`] when the
    /// vsync source is stopped and nobody has asked for it to start yet.
    pub fn raise(&self) -> LinkAction {
        let mut inner = self.lock();
        inner.raised += 1;
        if inner.link == LinkState::Stopped {
            inner.link = LinkState::StartRequested;
            LinkAction::Start
        } else {
            LinkAction::None
        }
    }

    /// The number of demands raised so far. Take it before a frame runs and
    /// hand it back to [`Self::answer`] or [`Self::finish_frame`] after.
    pub fn raised(&self) -> u64 {
        self.lock().raised
    }

    /// Whether a frame has answered every demand up to `raised`.
    pub fn is_answered(&self, raised: u64) -> bool {
        self.lock().answered == raised
    }

    /// Marks the demands up to `raised`, as read before a frame ran, as
    /// answered. A demand raised during the frame, such as an animation asking
    /// for the next one, stays open. Never stops the vsync source: for frames
    /// that are not delivered by it.
    pub fn answer(&self, raised: u64) {
        self.lock().answered = raised;
    }

    /// Like [`Self::answer`], for a frame delivered by the vsync source.
    /// Returns [`LinkAction::Stop`] when the source is running and no demand
    /// was raised since `raised` was read, so the next tick would find nothing
    /// to draw. The state is already stopped when this returns `Stop`.
    pub fn finish_frame(&self, raised: u64) -> LinkAction {
        let mut inner = self.lock();
        inner.answered = raised;
        if inner.link == LinkState::Running && inner.raised == raised {
            inner.link = LinkState::Stopped;
            LinkAction::Stop
        } else {
            LinkAction::None
        }
    }

    /// The vsync source is now delivering frames, whoever started it.
    pub fn link_started(&self) {
        self.lock().link = LinkState::Running;
    }

    /// The vsync source is no longer delivering frames, whoever stopped it.
    pub fn link_stopped(&self) {
        self.lock().link = LinkState::Stopped;
    }

    /// A start asked for by [`LinkAction::Start`] did not succeed, such as for
    /// a hidden window. The next demand asks again.
    pub fn start_failed(&self) {
        let mut inner = self.lock();
        if inner.link == LinkState::StartRequested {
            inner.link = LinkState::Stopped;
        }
    }
}

// The unit tests live in `crates/monocode-gpui/src/frame_loop_tests.rs`: this
// vendored crate's own test target does not build (its dev dependencies are
// not vendored), so they run through the app crate against the public API.
