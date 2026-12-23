use crate::support::{
    Event, FakeHotkeys, FakeStartup, FakeStorage, FakeWorker, World, configured, monitor_id, rect,
    usb_c,
};
use monitor_automation::{
    config::Config,
    protection::MonitorRule,
    tray::{
        geometry::{Point, Rect},
        popup_policy::Trigger,
        runtime::{
            Activation, EventQueue, Log, NativeEvent, Runtime, RuntimeRequest, TrayIcon, guarded,
            launch,
        },
        worker::WorkerCommand,
    },
};
use std::{cell::RefCell, collections::VecDeque, rc::Rc, sync::Arc};

#[cfg(windows)]
mod windows;

#[test]
fn events_queued_while_the_runtime_drains_arrive_in_order() {
    let harness = Harness::new(Config::default());
    let mut runtime = harness.runtime();
    let queue = harness.queue.clone();
    let click = Activation {
        point: Point { x: 10, y: 20 },
        trigger: Trigger::Click,
    };
    let enter = Activation {
        point: Point { x: 30, y: 40 },
        trigger: Trigger::Keyboard,
    };
    harness.icon.borrow_mut().on_restore = Some(Box::new(move || {
        queue.push(NativeEvent::Activate(click));
        queue.push(NativeEvent::Exit);
    }));
    let icon = rect(1, 2, 3, 4);
    harness.icon.borrow_mut().rect = Some(icon);

    harness.queue.push(NativeEvent::TaskbarCreated);
    harness.queue.push(NativeEvent::Activate(enter));

    assert_eq!(
        runtime.drain(),
        vec![
            RuntimeRequest::Activate {
                activation: enter,
                icon: Some(icon),
            },
            RuntimeRequest::Activate {
                activation: click,
                icon: Some(icon),
            },
            RuntimeRequest::Exit,
        ]
    );
    assert!(harness.queue.pop().is_none());
}

#[test]
fn a_hotkey_sets_its_bound_input_through_the_coordinator() {
    let harness = Harness::new(configured("ONE", None, &[(usb_c(), "Ctrl+Alt+1")]));
    let mut runtime = harness.runtime();

    harness.queue.push(NativeEvent::Hotkey(1));
    harness.queue.push(NativeEvent::Hotkey(2));

    assert!(runtime.drain().is_empty());
    let commands = harness.world.commands.borrow();
    let sets = commands
        .iter()
        .filter(|command| matches!(command, WorkerCommand::SetInput { .. }))
        .collect::<Vec<_>>();
    assert!(
        matches!(
            sets.as_slice(),
            [WorkerCommand::SetInput { monitor_id: id, input, .. }]
                if *id == monitor_id("ONE") && *input == usb_c().name()
        ),
        "{sets:?}"
    );
}

#[test]
fn a_settings_change_refreshes_the_icon_and_reaches_the_ui() {
    let harness = Harness::new(Config::default());
    let mut runtime = harness.runtime();
    harness.queue.push(NativeEvent::SettingsChanged);
    assert_eq!(runtime.drain(), vec![RuntimeRequest::SettingsChanged]);
    assert_eq!(harness.icon.borrow().refreshes, 1);
}

#[test]
fn a_display_change_reaches_the_ui_to_refresh_the_popup() {
    let harness = Harness::new(Config::default());
    let mut runtime = harness.runtime();
    harness.queue.push(NativeEvent::DisplaysChanged);
    assert_eq!(runtime.drain(), vec![RuntimeRequest::DisplaysChanged]);
    assert_eq!(harness.world.refreshes().len(), 1, "only the first one");
}

#[test]
fn a_display_change_lists_the_monitors_again_when_one_is_protected_unlike_the_others() {
    let mut config = Config::default();
    let monitors = &mut config.protection.monitors;
    monitors.insert(monitor_id("0001"), MonitorRule::Unprotected);
    let harness = Harness::new(config);
    let mut runtime = harness.runtime();
    harness.queue.push(NativeEvent::DisplaysChanged);
    runtime.drain();
    assert_eq!(harness.world.refreshes().len(), 2);
}

#[test]
fn failed_icon_add_or_restore_keeps_running_and_retries_on_taskbar_created() {
    let harness = Harness::new(Config::default());
    harness.icon.borrow_mut().results.extend([
        Err("synthetic add failure".to_owned()),
        Err("synthetic restore failure".to_owned()),
        Ok(()),
    ]);

    let mut runtime = harness.runtime();
    assert!(!harness.icon.borrow().present);

    harness.queue.push(NativeEvent::TaskbarCreated);
    assert!(runtime.drain().is_empty());
    assert!(!harness.icon.borrow().present);

    harness.queue.push(NativeEvent::TaskbarCreated);
    assert!(runtime.drain().is_empty());
    assert!(harness.icon.borrow().present);
    assert_eq!(harness.icon.borrow().restores, 3);
}

#[test]
fn a_second_launch_restores_a_missing_icon_and_opens_the_popup() {
    let harness = Harness::new(Config::default());
    harness
        .icon
        .borrow_mut()
        .results
        .extend([Err("synthetic add failure at sign-in".to_owned()), Ok(())]);
    let mut runtime = harness.runtime();
    assert!(!harness.icon.borrow().present);

    harness.queue.push(NativeEvent::Reopen);

    assert_eq!(runtime.drain(), vec![RuntimeRequest::Reopen { icon: None }]);
    assert!(harness.icon.borrow().present);
}

#[test]
fn callback_errors_and_panics_become_fatal_events() {
    let queue = EventQueue::new(|| {});

    let error = guarded(&queue, -1, || Err("synthetic failure".to_owned()));
    let panic = guarded(&queue, -1, || panic!("synthetic panic"));

    assert_eq!((error, panic), (-1, -1));
    let events = drain(&queue);
    assert!(
        matches!(
            events.as_slice(),
            [NativeEvent::Fatal(first), NativeEvent::Fatal(second)]
                if first.contains("synthetic failure") && second.contains("synthetic panic")
        ),
        "{events:?}"
    );
}

#[test]
fn a_fatal_event_reaches_the_ui_as_a_fatal_request() {
    let harness = Harness::new(Config::default());
    let mut runtime = harness.runtime();

    harness
        .queue
        .push(NativeEvent::Fatal("synthetic".to_owned()));

    assert_eq!(
        runtime.drain(),
        vec![RuntimeRequest::Fatal("synthetic".to_owned())]
    );
}

#[test]
fn a_second_instance_asks_the_first_to_show_itself_and_exits_before_any_ui() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let second = launch(
        || Ok(None::<Guard>),
        || {
            log.borrow_mut().push("first instance asked to show itself");
            Ok(())
        },
        || {
            log.borrow_mut().push("ui");
            Ok(())
        },
    );
    assert_eq!(second, Ok(()));
    assert_eq!(
        log.borrow().as_slice(),
        ["first instance asked to show itself"]
    );
    log.borrow_mut().clear();

    let first = launch(
        || {
            Ok(Some(Guard {
                log: Rc::clone(&log),
            }))
        },
        || {
            log.borrow_mut().push("first instance asked to show itself");
            Ok(())
        },
        || {
            log.borrow_mut().push("ui");
            Err("synthetic ui failure".to_owned())
        },
    );
    assert_eq!(first, Err("synthetic ui failure".to_owned()));
    assert_eq!(log.borrow().as_slice(), ["ui", "mutex released"]);
}

#[test]
fn exit_unregisters_hotkeys_and_removes_the_icon_before_joining_the_worker() {
    let harness = Harness::new(Config::default());
    let runtime = harness.runtime();
    harness.world.log.borrow_mut().clear();

    drop(runtime);

    assert_eq!(
        *harness.world.log.borrow(),
        [
            Event::ClearHotkeys,
            Event::IconRemoved,
            Event::WorkerStopped,
            Event::WindowDestroyed,
        ]
    );
}

fn drain(queue: &EventQueue) -> Vec<NativeEvent> {
    std::iter::from_fn(|| queue.pop()).collect()
}

fn quiet_log() -> Log {
    Arc::new(|_: &str| {})
}

struct Guard {
    log: Rc<RefCell<Vec<&'static str>>>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.log.borrow_mut().push("mutex released");
    }
}

type TestRuntime = Runtime<FakeIcon, FakeWindow, FakeStorage, FakeWorker, FakeHotkeys, FakeStartup>;

struct Harness {
    queue: EventQueue,
    icon: Rc<RefCell<FakeIconState>>,
    world: World,
}

impl Harness {
    fn new(config: Config) -> Self {
        Self {
            queue: EventQueue::new(|| {}),
            icon: Rc::default(),
            world: World::new(Ok(config)),
        }
    }

    fn runtime(&self) -> TestRuntime {
        Runtime::new(
            self.queue.clone(),
            quiet_log(),
            FakeWindow(Rc::clone(&self.world.log)),
            FakeIcon {
                state: Rc::clone(&self.icon),
                log: Rc::clone(&self.world.log),
            },
            self.world.hotkeys(),
            self.world.coordinator(),
        )
    }
}

#[derive(Default)]
struct FakeIconState {
    results: VecDeque<Result<(), String>>,
    present: bool,
    restores: usize,
    refreshes: usize,
    on_restore: Option<Box<dyn Fn()>>,
    rect: Option<Rect>,
}

struct FakeIcon {
    state: Rc<RefCell<FakeIconState>>,
    log: Rc<RefCell<Vec<Event>>>,
}

impl TrayIcon for FakeIcon {
    fn restore(&mut self) -> Result<(), String> {
        let (result, hook) = {
            let mut state = self.state.borrow_mut();
            state.restores += 1;
            let result = state.results.pop_front().unwrap_or(Ok(()));
            state.present = result.is_ok();
            (result, state.on_restore.take())
        };
        if let Some(hook) = hook {
            hook();
        }
        result
    }

    fn refresh(&mut self) {
        self.state.borrow_mut().refreshes += 1;
    }

    fn rect(&self) -> Option<Rect> {
        self.state.borrow().rect
    }

    fn remove(&mut self) {
        self.state.borrow_mut().present = false;
        self.log.borrow_mut().push(Event::IconRemoved);
    }
}

struct FakeWindow(Rc<RefCell<Vec<Event>>>);

impl Drop for FakeWindow {
    fn drop(&mut self) {
        self.0.borrow_mut().push(Event::WindowDestroyed);
    }
}
