#![cfg(windows)]

use monitor_automation::tray::windows::startup::{
    RunKeyBackend, Startup, StartupState, StartupStore, WindowsRunStore,
};
use std::{
    cell::RefCell,
    ffi::{OsStr, OsString},
    path::PathBuf,
    rc::Rc,
};

const CURRENT_EXE: &str = r"C:\Program Files\Monitor Automation\monitor-automation-tray.exe";

#[test]
fn actual_run_value_reports_disabled_enabled_stale_and_foreign_distinctly() {
    for (value, expected) in [
        (None, StartupState::Disabled),
        (
            Some(OsString::from(format!(r#""{CURRENT_EXE}""#))),
            StartupState::Enabled,
        ),
        (
            Some(OsString::from(
                r#""D:\Old Install\monitor-automation-tray.exe""#,
            )),
            StartupState::StaleApplicationPath,
        ),
        (
            Some(OsString::from(r#""C:\Tools\unrelated.exe" --quiet"#)),
            StartupState::ForeignValue,
        ),
    ] {
        let harness = Harness::new(value);
        let startup = harness.startup();

        assert_eq!(startup.state().expect("read startup state"), expected);
    }
}

#[test]
fn enable_writes_only_the_fully_quoted_current_executable_and_reads_it_back() {
    let harness = Harness::new(None);
    let mut startup = harness.startup();

    let state = startup.enable().expect("enable startup");

    assert_eq!(state, StartupState::Enabled);
    assert_eq!(
        harness.state.borrow().writes,
        vec![OsString::from(format!(r#""{CURRENT_EXE}""#))]
    );
    assert!(
        harness.state.borrow().reads >= 1,
        "enable must verify the stored value"
    );
}

#[test]
fn enable_fails_when_the_written_value_cannot_be_read_back() {
    let harness = Harness::new(None);
    harness.state.borrow_mut().ignore_writes = true;
    let mut startup = harness.startup();

    let error = startup
        .enable()
        .expect_err("missing read-back must fail enable");

    assert!(error.contains("verify"));
    assert_eq!(startup.state().unwrap(), StartupState::Disabled);
}

#[test]
fn disable_removes_owned_current_or_stale_values_and_verifies_removal() {
    for command in [
        format!(r#""{CURRENT_EXE}""#),
        r#""D:\Old Install\monitor-automation-tray.exe""#.to_owned(),
    ] {
        let harness = Harness::new(Some(command.into()));
        let mut startup = harness.startup();

        let state = startup.disable().expect("disable owned startup");

        assert_eq!(state, StartupState::Disabled);
        assert_eq!(harness.state.borrow().removals, 1);
        assert!(
            harness.state.borrow().reads >= 2,
            "disable must classify ownership and verify removal"
        );
    }
}

#[test]
fn disable_never_removes_a_foreign_value_and_failed_removal_is_not_success() {
    let foreign = OsString::from(r#""C:\Tools\unrelated.exe" --quiet"#);
    let foreign_harness = Harness::new(Some(foreign.clone()));
    let mut foreign_startup = foreign_harness.startup();

    let error = foreign_startup
        .disable()
        .expect_err("foreign startup value must be preserved");

    assert!(error.contains("foreign"));
    assert_eq!(foreign_harness.state.borrow().removals, 0);
    assert_eq!(foreign_harness.state.borrow().value, Some(foreign));

    let owned_harness = Harness::new(Some(format!(r#""{CURRENT_EXE}""#).into()));
    owned_harness.state.borrow_mut().ignore_removals = true;
    let mut owned_startup = owned_harness.startup();

    let error = owned_startup
        .disable()
        .expect_err("failed removal read-back must fail disable");

    assert!(error.contains("verify"));
    assert_eq!(owned_startup.state().unwrap(), StartupState::Enabled);
}

#[test]
fn absent_run_key_is_disabled_and_enable_creates_it_without_touching_hkcu() {
    let harness = RegistryHarness::new(false);
    let mut startup = harness.startup();

    assert_eq!(startup.state().unwrap(), StartupState::Disabled);
    assert_eq!(harness.state.borrow().value_reads, 0);
    assert_eq!(startup.disable().unwrap(), StartupState::Disabled);
    assert_eq!(harness.state.borrow().key_creations, 0);
    assert_eq!(harness.state.borrow().removals, 0);

    assert_eq!(startup.enable().unwrap(), StartupState::Enabled);
    let state = harness.state.borrow();
    assert!(state.key_exists);
    assert_eq!(state.key_creations, 1);
    assert_eq!(
        state.value,
        Some(OsString::from(format!(r#""{CURRENT_EXE}""#)))
    );
}

#[test]
fn existing_run_key_without_the_value_is_disabled_after_reading_the_key() {
    let harness = RegistryHarness::new(true);
    let startup = harness.startup();

    assert_eq!(startup.state().unwrap(), StartupState::Disabled);
    let state = harness.state.borrow();
    assert_eq!(state.value_reads, 1);
    assert_eq!(state.key_creations, 0);
}

struct Harness {
    state: Rc<RefCell<FakeStoreState>>,
}

impl Harness {
    fn new(value: Option<OsString>) -> Self {
        Self {
            state: Rc::new(RefCell::new(FakeStoreState {
                value,
                ..FakeStoreState::default()
            })),
        }
    }

    fn startup(&self) -> Startup<FakeStore> {
        Startup::new(
            FakeStore {
                state: Rc::clone(&self.state),
            },
            PathBuf::from(CURRENT_EXE),
        )
    }
}

struct RegistryHarness {
    state: Rc<RefCell<FakeRegistryState>>,
}

impl RegistryHarness {
    fn new(key_exists: bool) -> Self {
        Self {
            state: Rc::new(RefCell::new(FakeRegistryState {
                key_exists,
                ..FakeRegistryState::default()
            })),
        }
    }

    fn startup(&self) -> Startup<WindowsRunStore<FakeRunKeyBackend>> {
        Startup::new(
            WindowsRunStore::with_backend(FakeRunKeyBackend {
                state: Rc::clone(&self.state),
            }),
            PathBuf::from(CURRENT_EXE),
        )
    }
}

#[derive(Default)]
struct FakeRegistryState {
    key_exists: bool,
    value: Option<OsString>,
    value_reads: usize,
    key_creations: usize,
    removals: usize,
}

struct FakeRunKeyBackend {
    state: Rc<RefCell<FakeRegistryState>>,
}

impl RunKeyBackend for FakeRunKeyBackend {
    type Key = ();

    fn open_read(&self) -> Result<Option<Self::Key>, String> {
        Ok(self.state.borrow().key_exists.then_some(()))
    }

    fn open_write(&self) -> Result<Option<Self::Key>, String> {
        Ok(self.state.borrow().key_exists.then_some(()))
    }

    fn create(&self) -> Result<Self::Key, String> {
        let mut state = self.state.borrow_mut();
        state.key_creations += 1;
        state.key_exists = true;
        Ok(())
    }

    fn read_value(&self, _key: &Self::Key) -> Result<Option<OsString>, String> {
        let mut state = self.state.borrow_mut();
        state.value_reads += 1;
        Ok(state.value.clone())
    }

    fn write_value(&self, _key: &Self::Key, command: &OsStr) -> Result<(), String> {
        self.state.borrow_mut().value = Some(command.to_os_string());
        Ok(())
    }

    fn remove_value(&self, _key: &Self::Key) -> Result<(), String> {
        let mut state = self.state.borrow_mut();
        state.removals += 1;
        state.value = None;
        Ok(())
    }
}

#[derive(Default)]
struct FakeStoreState {
    value: Option<OsString>,
    reads: usize,
    writes: Vec<OsString>,
    removals: usize,
    ignore_writes: bool,
    ignore_removals: bool,
}

struct FakeStore {
    state: Rc<RefCell<FakeStoreState>>,
}

impl StartupStore for FakeStore {
    fn read(&self) -> Result<Option<OsString>, String> {
        let mut state = self.state.borrow_mut();
        state.reads += 1;
        Ok(state.value.clone())
    }

    fn write(&mut self, command: &OsStr) -> Result<(), String> {
        let mut state = self.state.borrow_mut();
        state.writes.push(command.to_os_string());
        if !state.ignore_writes {
            state.value = Some(command.to_os_string());
        }
        Ok(())
    }

    fn remove(&mut self) -> Result<(), String> {
        let mut state = self.state.borrow_mut();
        state.removals += 1;
        if !state.ignore_removals {
            state.value = None;
        }
        Ok(())
    }
}
