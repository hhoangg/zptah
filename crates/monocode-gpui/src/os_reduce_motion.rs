//! Feeds the OS "Reduce motion" setting into `App::set_reduce_motion`, so every animation in the
//! app (springs, `with_animation`, `pulse`) respects it. Until this existed nothing outside tests
//! ever called `set_reduce_motion`. The OS read and the change notification sit behind
//! `ReduceMotionSource`, so the wiring is tested without a window or AppKit.
#![cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
use gpui::App;
use std::{any::Any, rc::Rc};

/// Keeps an observation alive. Dropping it stops the notifications.
type ObserverGuard = Box<dyn Any>;

pub(crate) trait ReduceMotionSource: 'static {
    /// The OS setting, read now.
    fn read(&self) -> bool;
    /// Calls `notify` after the OS setting may have changed. It carries no value: the receiver
    /// reads again, so a burst of notifications cannot leave a stale value behind. It may be
    /// called from any thread.
    fn observe(&self, notify: Box<dyn Fn() + Send + Sync>) -> ObserverGuard;
}

/// Applies the current OS value now and keeps following it for the life of the app.
pub(crate) fn start(cx: &mut App) {
    #[cfg(target_os = "macos")]
    start_with(Rc::new(mac::WorkspaceSetting), cx);
    // Windows and Linux have no reader yet: GPUI keeps its default there.
    #[cfg(not(target_os = "macos"))]
    let _ = cx;
}

pub(crate) fn start_with(source: Rc<dyn ReduceMotionSource>, cx: &mut App) {
    cx.set_reduce_motion(source.read());
    let (tx, rx) = async_channel::unbounded::<()>();
    let guard = source.observe(Box::new(move || {
        let _ = tx.try_send(());
    }));
    cx.spawn(async move |cx| {
        // Held so the observation lasts as long as this task.
        let _guard = guard;
        while rx.recv().await.is_ok() {
            let reduce = source.read();
            cx.update(|cx| cx.set_reduce_motion(reduce));
        }
    })
    .detach();
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{ObserverGuard, ReduceMotionSource};
    use block2::RcBlock;
    use objc2::{
        rc::Retained,
        runtime::{AnyObject, ProtocolObject},
    };
    use objc2_app_kit::{NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification};
    use objc2_foundation::{
        NSNotification, NSNotificationCenter, NSObjectProtocol, NSOperationQueue,
    };
    use std::ptr::NonNull;

    /// `NSWorkspace.accessibilityDisplayShouldReduceMotion` and its change notification.
    pub(super) struct WorkspaceSetting;

    struct Observation {
        center: Retained<NSNotificationCenter>,
        token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
    }

    impl Drop for Observation {
        fn drop(&mut self) {
            // SAFETY: `token` is what `addObserverForName` returned for this center.
            unsafe {
                self.center
                    .removeObserver(AsRef::<AnyObject>::as_ref(&*self.token))
            };
        }
    }

    impl ReduceMotionSource for WorkspaceSetting {
        fn read(&self) -> bool {
            NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
        }

        fn observe(&self, notify: Box<dyn Fn() + Send + Sync>) -> ObserverGuard {
            // The workspace center, not the default one: the accessibility notification is
            // posted there.
            let center = NSWorkspace::sharedWorkspace().notificationCenter();
            let block = RcBlock::new(move |_: NonNull<NSNotification>| notify());
            // SAFETY: the name is a framework constant, the block only calls `notify`, which is
            // `Send + Sync`, and the main queue runs it on the main thread.
            let token = unsafe {
                center.addObserverForName_object_queue_usingBlock(
                    Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                    None,
                    Some(&NSOperationQueue::mainQueue()),
                    &block,
                )
            };
            Box::new(Observation { center, token })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_setting_reads_stably_and_an_observation_can_start_and_stop() {
            let source = WorkspaceSetting;
            assert_eq!(source.read(), source.read());
            drop(source.observe(Box::new(|| {})));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use std::{
        cell::{Cell, RefCell},
        sync::{Arc, Mutex},
    };

    /// An OS stand-in: tests set the value, then fire the registered notification by hand.
    #[derive(Default)]
    struct FakeOs {
        value: Cell<bool>,
        notify: RefCell<Option<Arc<dyn Fn() + Send + Sync>>>,
        observers: Cell<usize>,
        stopped: Arc<Mutex<usize>>,
    }

    struct Stop(Arc<Mutex<usize>>);
    impl Drop for Stop {
        fn drop(&mut self) {
            *self.0.lock().unwrap() += 1;
        }
    }

    impl ReduceMotionSource for FakeOs {
        fn read(&self) -> bool {
            self.value.get()
        }
        fn observe(&self, notify: Box<dyn Fn() + Send + Sync>) -> ObserverGuard {
            self.observers.set(self.observers.get() + 1);
            *self.notify.borrow_mut() = Some(Arc::from(notify));
            Box::new(Stop(self.stopped.clone()))
        }
    }

    impl FakeOs {
        fn change(&self, value: bool) {
            self.value.set(value);
            let notify = self
                .notify
                .borrow()
                .clone()
                .expect("an observer is registered");
            notify();
        }
    }

    #[gpui::test]
    fn start_applies_the_os_value_before_any_notification(cx: &mut TestAppContext) {
        for os_value in [true, false] {
            let os = Rc::new(FakeOs::default());
            os.value.set(os_value);
            // Start from the opposite value so a skipped read cannot pass.
            cx.update(|cx| cx.set_reduce_motion(!os_value));
            cx.update(|cx| start_with(os.clone(), cx));
            assert_eq!(cx.update(|cx| cx.reduce_motion()), os_value);
            assert_eq!(os.observers.get(), 1);
        }
    }

    #[gpui::test]
    fn a_notification_updates_the_app_in_both_directions(cx: &mut TestAppContext) {
        let os = Rc::new(FakeOs::default());
        cx.update(|cx| start_with(os.clone(), cx));
        assert!(!cx.update(|cx| cx.reduce_motion()));

        os.change(true);
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.reduce_motion()));

        os.change(false);
        cx.run_until_parked();
        assert!(!cx.update(|cx| cx.reduce_motion()));
    }

    #[gpui::test]
    fn a_burst_of_notifications_ends_on_the_latest_os_value(cx: &mut TestAppContext) {
        let os = Rc::new(FakeOs::default());
        cx.update(|cx| start_with(os.clone(), cx));

        os.change(true);
        os.change(false);
        os.change(true);
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.reduce_motion()));

        os.change(true);
        os.change(false);
        cx.run_until_parked();
        assert!(!cx.update(|cx| cx.reduce_motion()));
    }

    #[gpui::test]
    fn the_observation_lives_for_the_app(cx: &mut TestAppContext) {
        let os = Rc::new(FakeOs::default());
        cx.update(|cx| start_with(os.clone(), cx));
        os.change(true);
        cx.run_until_parked();
        assert_eq!(*os.stopped.lock().unwrap(), 0);
    }
}
