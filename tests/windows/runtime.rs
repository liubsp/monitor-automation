use monitor_automation::{
    config::Config,
    identity::MonitorId,
    input::Input,
    shortcut::Shortcut,
    tray::{
        coordinator::{Coordinator, CoordinatorWorker},
        geometry::{Point, Rect},
        popup_policy::Trigger,
        settings::{HotkeyRegistrar, SettingsStorage, ShortcutBinding, WorkerTarget},
        startup::{StartupState, StartupTarget},
        windows::{
            icon::{NIN_KEYSELECT, NotifyCallback, decode_notify_callback},
            instance::{InstanceState, StartupAction, startup_action},
            runtime::{
                Activation, EventQueue, HotkeyBindings, ICON_CALLBACK, ICON_ID, Log, NativeEvent,
                REOPEN_MESSAGE, Runtime, RuntimeRequest, TrayIcon, WindowState, guarded, launch,
            },
        },
        worker::{WorkerCommand, WorkerEvent},
    },
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    rc::Rc,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::{
        Shell::NIN_SELECT,
        WindowsAndMessaging::{
            MSG, PM_REMOVE, PeekMessageW, WM_CLOSE, WM_CONTEXTMENU, WM_HOTKEY, WM_LBUTTONDBLCLK,
            WM_LBUTTONDOWN, WM_LBUTTONUP, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETTINGCHANGE,
        },
    },
};

const TASKBAR_CREATED: u32 = 0xc123;
const REPEAT_WINDOW: Duration = Duration::from_millis(500);

#[test]
fn tray_hotkey_and_taskbar_messages_are_queued_as_plain_events_and_each_push_wakes() {
    let wakes = Rc::new(RefCell::new(0));
    let queue = EventQueue::new({
        let wakes = Rc::clone(&wakes);
        move || *wakes.borrow_mut() += 1
    });
    let mut window = window_state(&queue);
    let now = Instant::now();

    assert!(window.handle(ICON_CALLBACK, point(1700, 1390), notify(NIN_SELECT), now));
    assert!(window.handle(WM_HOTKEY, WPARAM(7), LPARAM(0), now));
    assert!(window.handle(TASKBAR_CREATED, WPARAM(0), LPARAM(0), now));
    assert!(window.handle(WM_CLOSE, WPARAM(0), LPARAM(0), now));

    assert_eq!(
        drain(&queue),
        vec![
            NativeEvent::Activate(Activation {
                point: Point { x: 1700, y: 1390 },
                trigger: Trigger::Click,
            }),
            NativeEvent::Hotkey(7),
            NativeEvent::TaskbarCreated,
            NativeEvent::Exit,
        ]
    );
    assert_eq!(*wakes.borrow(), 4);
}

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
    let target = binding(USB_C, "Ctrl+Alt+1");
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
            if *monitor_id == target.monitor_id && *input == USB_C.name()
    ));
}

#[test]
fn each_real_tray_message_sequence_produces_one_activation_per_click() {
    let left = [WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT];
    let right = [
        WM_RBUTTONDOWN,
        WM_RBUTTONUP,
        WM_SETTINGCHANGE,
        WM_CONTEXTMENU,
    ];
    let double = [
        WM_LBUTTONDOWN,
        WM_LBUTTONUP,
        NIN_SELECT,
        WM_LBUTTONDBLCLK,
        WM_LBUTTONUP,
        NIN_SELECT,
    ];
    let enter = [NIN_KEYSELECT, NIN_KEYSELECT];

    for (sequence, triggers) in [
        (&left[..], &[Trigger::Click][..]),
        (&right[..], &[Trigger::Click]),
        (&double[..], &[Trigger::Click, Trigger::DoubleClick]),
        (&enter[..], &[Trigger::Keyboard]),
    ] {
        let queue = EventQueue::new(|| {});
        let mut window = window_state(&queue);
        let start = Instant::now();
        for (step, event) in sequence.iter().enumerate() {
            let at = start + Duration::from_millis(40 * step as u64);
            window.handle(ICON_CALLBACK, point(1700, 1390), notify(*event), at);
        }
        let activations = triggers
            .iter()
            .map(|&trigger| {
                NativeEvent::Activate(Activation {
                    point: Point { x: 1700, y: 1390 },
                    trigger,
                })
            })
            .collect::<Vec<_>>();
        assert_eq!(drain(&queue), activations, "sequence {sequence:x?}");
    }
}

#[test]
fn a_double_clicks_trailing_select_is_dropped_even_after_the_repeat_window() {
    let queue = EventQueue::new(|| {});
    let mut window = window_state(&queue);
    let start = Instant::now();
    let later = |ms| start + Duration::from_millis(ms);

    window.handle(ICON_CALLBACK, WPARAM(0), notify(NIN_SELECT), later(0));
    window.handle(
        ICON_CALLBACK,
        WPARAM(0),
        notify(WM_LBUTTONDBLCLK),
        later(450),
    );
    window.handle(ICON_CALLBACK, WPARAM(0), notify(NIN_SELECT), later(600));

    assert_eq!(triggers(&queue), [Trigger::Click, Trigger::DoubleClick]);
}

#[test]
fn a_right_click_soon_after_a_left_click_repeats_it() {
    let queue = EventQueue::new(|| {});
    let mut window = window_state(&queue);
    let start = Instant::now();

    window.handle(ICON_CALLBACK, WPARAM(0), notify(NIN_SELECT), start);
    window.handle(
        ICON_CALLBACK,
        WPARAM(0),
        notify(WM_CONTEXTMENU),
        start + Duration::from_millis(200),
    );

    assert_eq!(drain(&queue).len(), 1);
}

#[test]
fn activations_beyond_the_repeat_window_each_count_and_double_click_suppression_expires() {
    let queue = EventQueue::new(|| {});
    let mut window = window_state(&queue);
    let start = Instant::now();
    let later = |ms| start + Duration::from_millis(ms);

    window.handle(ICON_CALLBACK, WPARAM(0), notify(NIN_SELECT), later(0));
    window.handle(ICON_CALLBACK, WPARAM(0), notify(WM_CONTEXTMENU), later(600));
    window.handle(
        ICON_CALLBACK,
        WPARAM(0),
        notify(WM_LBUTTONDBLCLK),
        later(1200),
    );
    window.handle(ICON_CALLBACK, WPARAM(0), notify(NIN_SELECT), later(1800));

    assert_eq!(
        triggers(&queue),
        [
            Trigger::Click,
            Trigger::Click,
            Trigger::DoubleClick,
            Trigger::Click
        ]
    );
}

#[test]
fn a_settings_change_refreshes_the_icon_and_reaches_the_ui() {
    let queue = EventQueue::new(|| {});
    let mut window = window_state(&queue);
    assert!(window.handle(WM_SETTINGCHANGE, WPARAM(0), LPARAM(0), Instant::now()));
    assert_eq!(drain(&queue), vec![NativeEvent::SettingsChanged]);

    let harness = Harness::new(Ok(Config::default()));
    let mut runtime = harness.runtime();
    harness.queue.push(NativeEvent::SettingsChanged);
    assert_eq!(runtime.drain(), vec![RuntimeRequest::SettingsChanged]);
    assert_eq!(harness.icon.borrow().refreshes, 1);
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
    let queue = EventQueue::new(|| {});
    let mut window = window_state(&queue);
    assert!(window.handle(REOPEN_MESSAGE, WPARAM(0), LPARAM(0), Instant::now()));
    assert_eq!(drain(&queue), vec![NativeEvent::Reopen]);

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
fn window_procedure_errors_and_panics_become_fatal_events_without_a_quit_message() {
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
    let mut message = MSG::default();
    assert!(!unsafe { PeekMessageW(&mut message, None, WM_QUIT, WM_QUIT, PM_REMOVE) }.as_bool());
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
    assert_eq!(
        startup_action(InstanceState::AlreadyRunning),
        StartupAction::Exit
    );
    assert_eq!(
        InstanceState::name_for_session(73),
        r"Local\monitor-automation-tray-73"
    );

    let log = Rc::new(RefCell::new(Vec::new()));
    let second = launch(
        || Ok((InstanceState::AlreadyRunning, None::<Guard>)),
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
            Ok((
                InstanceState::Acquired,
                Some(Guard {
                    log: Rc::clone(&log),
                }),
            ))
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

    runtime.exit();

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

#[test]
fn version_four_callback_decodes_event_and_icon_id_from_lparam_words() {
    let lparam = isize::try_from((0x42_u32 << 16) | WM_RBUTTONUP).unwrap();

    assert_eq!(
        decode_notify_callback(lparam),
        NotifyCallback {
            event: WM_RBUTTONUP,
            icon_id: 0x42,
        }
    );
}

fn window_state(queue: &EventQueue) -> WindowState {
    WindowState::new(queue.clone(), TASKBAR_CREATED, REPEAT_WINDOW, quiet_log())
}

fn point(x: u16, y: u16) -> WPARAM {
    WPARAM(((usize::from(y)) << 16) | usize::from(x))
}

fn notify(event: u32) -> LPARAM {
    LPARAM(((ICON_ID << 16) | event) as isize)
}

fn drain(queue: &EventQueue) -> Vec<NativeEvent> {
    std::iter::from_fn(|| queue.pop()).collect()
}

fn triggers(queue: &EventQueue) -> Vec<Trigger> {
    drain(queue)
        .into_iter()
        .map(|event| match event {
            NativeEvent::Activate(activation) => activation.trigger,
            other => panic!("unexpected {other:?}"),
        })
        .collect()
}

fn quiet_log() -> Log {
    Rc::new(|_: &str| {})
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
    load: Result<Config, String>,
}

impl Harness {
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
            load,
        }
    }

    fn runtime(&self) -> TestRuntime {
        let worker = FakeWorker {
            commands: Rc::clone(&self.commands),
            log: Rc::clone(&self.log),
        };
        let coordinator = Coordinator::new(
            FakeStorage(self.load.clone()),
            worker,
            self.hotkeys.clone(),
            FakeStartup,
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

struct FakeStorage(Result<Config, String>);

impl SettingsStorage for FakeStorage {
    fn load(&mut self) -> Result<Config, String> {
        self.0.clone()
    }

    fn save(&mut self, _config: &Config) -> Result<(), String> {
        Ok(())
    }

    fn backup_path(&self) -> std::path::PathBuf {
        "synthetic.bak".into()
    }

    fn back_up(&mut self) -> Result<(), String> {
        Ok(())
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

struct FakeStartup;

impl StartupTarget for FakeStartup {
    fn state(&self) -> Result<StartupState, String> {
        Ok(StartupState::Disabled)
    }

    fn enable(&mut self) -> Result<StartupState, String> {
        Ok(StartupState::Enabled)
    }

    fn disable(&mut self) -> Result<StartupState, String> {
        Ok(StartupState::Disabled)
    }
}

fn binding(input: Input, shortcut: &str) -> ShortcutBinding {
    ShortcutBinding {
        monitor_id: "TST-PANEL-SYNTHETIC"
            .parse::<MonitorId>()
            .expect("synthetic monitor ID"),
        input: input.name(),
        shortcut: shortcut.parse::<Shortcut>().expect("synthetic shortcut"),
    }
}

const USB_C: Input = Input::named(0x1a, "usb-c", "USB-C");
