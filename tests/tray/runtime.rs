use crate::support::{FakeStartup, FakeStorage, World, binding, monitor_id, usb_c};
use monitor_automation::{
    config::Config,
    protection::MonitorRule,
    tray::{
        coordinator::{Coordinator, CoordinatorWorker},
        geometry::{Point, Rect},
        popup_policy::Trigger,
        runtime::{
            Activation, EventQueue, HotkeyBindings, Log, NativeEvent, Runtime, RuntimeRequest,
            TrayIcon, guarded, launch,
        },
        settings_controller::{HotkeyRegistrar, ShortcutBinding, WorkerTarget},
        worker::{WorkerCommand, WorkerEvent},
    },
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    rc::Rc,
    sync::Arc,
};

#[cfg(windows)]
mod windows;

#[test]
fn events_queued_while_the_runtime_drains_arrive_in_order() {
    let harness = Harness::new(Ok(Config::default()));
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
    let icon = Rect {
        left: 1,
        top: 2,
        right: 3,
        bottom: 4,
    };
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
    let harness = Harness::new(Ok(Config::default()));
    let mut runtime = harness.runtime();
    let target = binding(usb_c(), "Ctrl+Alt+1");
    let native_id = harness.hotkeys.bind(target.clone());

    harness.queue.push(NativeEvent::Hotkey(native_id));
    harness.queue.push(NativeEvent::Hotkey(native_id + 1));

    assert!(runtime.drain().is_empty());
    let set_commands = harness
        .commands
        .borrow()
        .iter()
        .filter(|command| matches!(command, WorkerCommand::SetInput { .. }))
        .cloned()
        .collect::<Vec<_>>();
    assert!(matches!(
        set_commands.as_slice(),
        [WorkerCommand::SetInput { monitor_id, input, .. }]
            if *monitor_id == target.monitor_id && *input == usb_c().name()
    ));
}

#[test]
fn a_settings_change_refreshes_the_icon_and_reaches_the_ui() {
    let harness = Harness::new(Ok(Config::default()));
    let mut runtime = harness.runtime();
    harness.queue.push(NativeEvent::SettingsChanged);
    assert_eq!(runtime.drain(), vec![RuntimeRequest::SettingsChanged]);
    assert_eq!(harness.icon.borrow().refreshes, 1);
}

#[test]
fn a_display_change_reaches_the_ui_to_refresh_the_popup() {
    let harness = Harness::new(Ok(Config::default()));
    let mut runtime = harness.runtime();
    harness.queue.push(NativeEvent::DisplaysChanged);
    assert_eq!(runtime.drain(), vec![RuntimeRequest::DisplaysChanged]);
    assert_eq!(harness.listings(), 1, "only the first one");
}

#[test]
fn a_display_change_lists_the_monitors_again_when_one_is_protected_unlike_the_others() {
    let mut config = Config::default();
    let monitors = &mut config.protection.monitors;
    monitors.insert(monitor_id("0001"), MonitorRule::Unprotected);
    let harness = Harness::new(Ok(config));
    let mut runtime = harness.runtime();
    harness.queue.push(NativeEvent::DisplaysChanged);
    runtime.drain();
    assert_eq!(harness.listings(), 2);
}

#[test]
fn failed_icon_add_or_restore_keeps_running_and_retries_on_taskbar_created() {
    let harness = Harness::new(Ok(Config::default()));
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
    let harness = Harness::new(Ok(Config::default()));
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
    let harness = Harness::new(Ok(Config::default()));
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
    let harness = Harness::new(Ok(Config::default()));
    let runtime = harness.runtime();
    harness.log.borrow_mut().clear();

    drop(runtime);

    assert_eq!(
        harness.log.borrow().as_slice(),
        [
            "hotkeys cleared",
            "icon removed",
            "worker joined",
            "window destroyed"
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

type Events = Rc<RefCell<Vec<&'static str>>>;

type TestRuntime = Runtime<FakeIcon, FakeWindow, FakeStorage, FakeWorker, FakeHotkeys, FakeStartup>;

struct Harness {
    queue: EventQueue,
    log: Events,
    icon: Rc<RefCell<FakeIconState>>,
    hotkeys: FakeHotkeys,
    commands: Rc<RefCell<Vec<WorkerCommand>>>,
    world: World,
}

impl Harness {
    /// How often the worker was asked to list the monitors.
    fn listings(&self) -> usize {
        let commands = self.commands.borrow();
        let refreshes = commands
            .iter()
            .filter(|command| matches!(command, WorkerCommand::Refresh { .. }));
        refreshes.count()
    }

    fn new(load: Result<Config, String>) -> Self {
        let log = Rc::new(RefCell::new(Vec::new()));
        Self {
            queue: EventQueue::new(|| {}),
            icon: Rc::new(RefCell::new(FakeIconState::default())),
            hotkeys: FakeHotkeys {
                state: Rc::new(RefCell::new(BTreeMap::new())),
                log: Rc::clone(&log),
            },
            commands: Rc::new(RefCell::new(Vec::new())),
            log,
            world: World::new(load),
        }
    }

    fn runtime(&self) -> TestRuntime {
        let worker = FakeWorker {
            commands: Rc::clone(&self.commands),
            log: Rc::clone(&self.log),
        };
        let coordinator = Coordinator::new(
            self.world.storage(),
            worker,
            self.hotkeys.clone(),
            self.world.startup(),
            None,
            self.world.guarded.protector(),
        )
        .expect("coordinator");
        Runtime::new(
            self.queue.clone(),
            quiet_log(),
            FakeWindow {
                log: Rc::clone(&self.log),
            },
            FakeIcon {
                state: Rc::clone(&self.icon),
                log: Rc::clone(&self.log),
            },
            self.hotkeys.clone(),
            coordinator,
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
    log: Events,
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
        self.log.borrow_mut().push("icon removed");
    }
}

struct FakeWindow {
    log: Events,
}

impl Drop for FakeWindow {
    fn drop(&mut self) {
        self.log.borrow_mut().push("window destroyed");
    }
}

#[derive(Clone)]
struct FakeHotkeys {
    state: Rc<RefCell<BTreeMap<usize, ShortcutBinding>>>,
    log: Events,
}

impl FakeHotkeys {
    fn bind(&self, binding: ShortcutBinding) -> usize {
        let mut state = self.state.borrow_mut();
        let id = state.len() + 1;
        state.insert(id, binding);
        id
    }
}

impl HotkeyRegistrar for FakeHotkeys {
    fn clear(&mut self) {
        self.state.borrow_mut().clear();
        self.log.borrow_mut().push("hotkeys cleared");
    }

    fn register(&mut self, binding: &ShortcutBinding) -> Result<(), String> {
        self.bind(binding.clone());
        Ok(())
    }
}

impl HotkeyBindings for FakeHotkeys {
    fn binding(&self, native_id: usize) -> Option<ShortcutBinding> {
        self.state.borrow().get(&native_id).cloned()
    }
}

struct FakeTarget;

impl WorkerTarget for FakeTarget {
    fn reload_config(&mut self, _config: Config) -> Result<(), String> {
        Ok(())
    }
}

struct FakeWorker {
    commands: Rc<RefCell<Vec<WorkerCommand>>>,
    log: Events,
}

impl CoordinatorWorker for FakeWorker {
    type Target = FakeTarget;

    fn command_target(&self) -> Self::Target {
        FakeTarget
    }

    fn send(&self, command: WorkerCommand) -> Result<(), String> {
        self.commands.borrow_mut().push(command);
        Ok(())
    }

    fn try_recv(&self) -> Option<WorkerEvent> {
        None
    }

    fn shutdown(&mut self) {
        self.log.borrow_mut().push("worker joined");
    }
}
