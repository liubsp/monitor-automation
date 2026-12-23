//! Renders the tray popup and Settings offscreen, in the light and dark
//! themes and the look of the system it runs on, from fictional monitors, and
//! writes them as PNG files to the directory given on the command line:
//!
//! ```text
//! cargo run --example screenshots -- docs/images          # on Windows
//! cargo run --example screenshots -- docs/images/macos    # on macOS
//! ```
//!
//! The monitors are fakes behind the DDC/CI interface. Everything above them
//! is the app's own code, with stand-ins for the settings file and for what
//! the tray asks of the system.

fn main() -> std::process::ExitCode {
    let Some(directory) = std::env::args_os().nth(1) else {
        eprintln!("usage: screenshots <output directory>");
        return std::process::ExitCode::from(2);
    };
    match render::render_all(std::path::Path::new(&directory)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}

mod render {
    use cpui::{App, Bitmap, ClipboardImage, Theme, Ui};
    use cpui_test::{Harness, Setup};
    use monitor_automation::{
        config::Config,
        identity::{MonitorId, MonitorIdentity},
        monitor::{
            Connection, DdcAccess, DdcError, DdcHandle, DdcValue, DetectedMonitor, NoHandle,
        },
        profile::ProfileRegistry,
        protection::{
            Access, App as ProtectedApp, AppId, AppRule, MonitorRule, Protection,
            guard::{Session, Shade, System},
            policy::Holder,
            protector::{Protector, Timer},
        },
        tray::{
            coordinator::{Coordinator, KeepAwake},
            popup_view::{PopupContent, popup_content},
            protection_view::{ProtectionSection, protection_section},
            settings_controller::{HotkeyRegistrar, SettingsStorage, ShortcutBinding},
            settings_model::CaptureInput,
            startup::{StartupState, StartupTarget},
            ui::{
                popup,
                settings_window::{CaptureNative, SettingsWindow},
                theme::{Accent, Look},
            },
            worker::Worker,
        },
    };
    use std::{
        collections::BTreeMap,
        convert::Infallible,
        fs,
        path::{Path, PathBuf},
        thread,
        time::Duration,
    };

    const SCALE: f32 = 1.5;
    /// Tall enough for the whole Settings form without scrolling.
    const SETTINGS_HEIGHT: f32 = if cfg!(target_os = "macos") {
        1480.0
    } else {
        2145.0
    };

    /// The fictional model's USB-C port uses a vendor code, which its profile
    /// names.
    const PROFILES: &str = r#"(
        version: 1,
        profiles: [
            (
                name: "Example 27Q",
                manufacturer_id: "XEX",
                product_code: 0x0001,
                model_name: "Example 27Q",
                names: [(value: 0x1B, name: "usb-c", label: "USB-C")],
            ),
        ],
    )"#;

    /// A fictional monitor's identity, capabilities, and current input, and
    /// whether Windows uses it.
    struct Fake {
        in_use: bool,
        manufacturer: &'static str,
        product_code: u16,
        model: &'static str,
        serial: &'static str,
        capabilities: &'static str,
        current: u16,
    }

    const MONITORS: [Fake; 4] = [
        Fake {
            in_use: true,
            manufacturer: "XEX",
            product_code: 0x0001,
            model: "Example 27Q",
            serial: "0001",
            capabilities: "(prot(monitor)type(lcd)model(Example 27Q)vcp(10 12 60(0F 1B 11))mccs_ver(2.2))",
            current: 0x0f,
        },
        Fake {
            in_use: true,
            manufacturer: "XEX",
            product_code: 0x0002,
            model: "Example 32U",
            serial: "0002",
            capabilities: "(prot(monitor)type(lcd)model(Example 32U)vcp(10 12 60(0F 11 1D))mccs_ver(2.2))",
            current: 0x11,
        },
        Fake {
            in_use: true,
            manufacturer: "XSM",
            product_code: 0x0003,
            model: "Sample 24",
            serial: "0003",
            capabilities: "(prot(monitor)type(lcd)model(Sample 24)vcp(10 12)mccs_ver(2.2))",
            current: 0x0f,
        },
        Fake {
            in_use: false,
            manufacturer: "XTV",
            product_code: 0x0004,
            model: "Sample TV",
            serial: "0004",
            capabilities: "",
            current: 0,
        },
    ];

    struct FakeDdc {
        model: &'static str,
        capabilities: &'static str,
        current: u16,
    }

    impl DdcHandle for FakeDdc {
        fn description(&self) -> &str {
            self.model
        }

        fn capabilities(&mut self) -> Result<String, DdcError> {
            Ok(self.capabilities.to_owned())
        }

        fn get_vcp_feature(&mut self, _code: u8) -> Result<DdcValue, DdcError> {
            Ok(DdcValue {
                current: self.current,
                maximum: 0,
            })
        }

        fn set_vcp_feature(&mut self, _code: u8, _value: u16) -> Result<(), DdcError> {
            Err(DdcError::new("the screenshots never switch inputs"))
        }
    }

    fn identity(fake: &Fake) -> MonitorIdentity {
        MonitorIdentity {
            manufacturer_id: fake.manufacturer.to_owned(),
            product_code: fake.product_code,
            model_name: Some(fake.model.to_owned()),
            serial_number: Some(fake.serial.to_owned()),
            numeric_serial: None,
            os_instance_id: None,
        }
    }

    fn detected(fake: &Fake, index: usize) -> DetectedMonitor {
        let identity = identity(fake);
        DetectedMonitor {
            id: MonitorId::from_identity(&identity),
            identity,
            connection: Connection {
                source_name: fake.in_use.then(|| format!(r"\\.\DISPLAY{}", index + 1)),
                target_name: None,
            },
            ddc: if fake.in_use {
                DdcAccess::Available(Box::new(FakeDdc {
                    model: fake.model,
                    capabilities: fake.capabilities,
                    current: fake.current,
                }))
            } else {
                DdcAccess::Missing {
                    description: fake.model.to_owned(),
                    reason: NoHandle::NotInUse,
                }
            },
        }
    }

    fn id(fake: &Fake) -> MonitorId {
        MonitorId::from_identity(&identity(fake))
    }

    /// The first monitor has an alias and two shortcuts; the second has one
    /// shortcut and no alias.
    fn config() -> Config {
        let [desk, side, ..] = &MONITORS;
        let mut config = Config {
            keep_awake: true,
            ..Config::default()
        };
        config
            .set_alias(id(desk), "Desk", &[])
            .expect("a valid alias");
        for (monitor, input, shortcut) in [
            (desk, "displayport-1", "Ctrl+Alt+1"),
            (desk, "usb-c", "Ctrl+Alt+2"),
            (side, "hdmi-1", "Win+F13"),
        ] {
            config
                .monitors
                .entry(id(monitor))
                .or_default()
                .shortcuts
                .insert(
                    input.parse().expect("a valid input name"),
                    shortcut.parse().expect("a valid shortcut"),
                );
        }
        let meeting = app("Example Meeting");
        config.protection = Protection {
            enabled: true,
            apps: BTreeMap::from([(
                meeting.id,
                AppRule {
                    name: meeting.name,
                    access: Access::Allow,
                },
            )]),
            monitors: BTreeMap::from([(id(side), MonitorRule::Unprotected)]),
            ..Protection::default()
        };
        config
    }

    fn app(name: &str) -> ProtectedApp {
        ProtectedApp {
            id: AppId::new(name),
            name: name.to_owned(),
        }
    }

    /// The monitors that are there: macOS uses every display it knows of.
    fn monitors() -> impl Iterator<Item = DetectedMonitor> {
        MONITORS
            .iter()
            .enumerate()
            .filter(|(_, fake)| fake.in_use || cfg!(windows))
            .map(|(index, fake)| detected(fake, index))
    }

    /// A computer in use, which a tool keeps awake.
    struct Computer;

    impl System for Computer {
        fn idle(&mut self) -> Duration {
            Duration::ZERO
        }

        fn holders(&mut self, _settings: &Protection) -> Vec<Holder> {
            vec![Holder {
                asks: true,
                ..Holder::of(app("Example Awake"))
            }]
        }

        fn session(&self) -> Session {
            Session::InUse
        }

        fn displays_asleep(&self) -> bool {
            false
        }

        fn displays(&mut self) -> Vec<String> {
            monitors()
                .filter_map(|monitor| monitor.connection.source_name)
                .collect()
        }

        fn shade(&mut self, _shades: &[Shade], _keyboard: bool) {}

        fn turn_off(&mut self) {}

        fn keep_awake(&mut self, _awake: bool) {}
    }

    struct NoTimer;

    impl Timer for NoTimer {
        fn set(&self, _delay: Duration) {}
    }

    struct Storage;

    impl SettingsStorage for Storage {
        fn load(&mut self) -> Result<Config, String> {
            Ok(config())
        }

        fn save(&mut self, _config: &Config) -> Result<(), String> {
            Err("the screenshots never save".to_owned())
        }

        fn backup_path(&self) -> PathBuf {
            PathBuf::from("config.ron.bak")
        }

        fn back_up(&mut self) -> Result<(), String> {
            Err("the screenshots never save".to_owned())
        }
    }

    /// Accepts every shortcut, as when no other program holds them.
    struct Hotkeys;

    impl HotkeyRegistrar for Hotkeys {
        fn clear(&mut self) {}

        fn register(&mut self, _binding: &ShortcutBinding) -> Result<(), String> {
            Ok(())
        }
    }

    struct Startup;

    impl StartupTarget for Startup {
        fn state(&self) -> Result<StartupState, String> {
            Ok(StartupState::Enabled)
        }

        fn enable(&mut self) -> Result<StartupState, String> {
            Ok(StartupState::Enabled)
        }

        fn disable(&mut self) -> Result<StartupState, String> {
            Ok(StartupState::Disabled)
        }
    }

    type Tray = Coordinator<Storage, Worker, Hotkeys, Startup>;

    /// The tray once the worker has listed the monitors and read their inputs.
    fn tray() -> Tray {
        let worker = Worker::spawn(
            config(),
            ProfileRegistry::from_ron(PROFILES).expect("valid profiles"),
            || Ok::<_, Infallible>(monitors().collect()),
            || {},
        );
        let mut tick: Box<dyn Fn()> = Box::new(|| {});
        let protector = Protector::start(
            Box::new(Computer),
            Box::new(|_| {}),
            || vec![app("Example Player")],
            |callback| {
                tick = callback;
                NoTimer
            },
        );
        let mut tray = Coordinator::new(Storage, worker, Hotkeys, Startup, None, protector)
            .expect("the worker runs");
        while tray.popup().monitors().is_empty()
            || tray.popup().monitors().iter().any(|monitor| {
                !monitor.summary.inputs.is_empty() && monitor.current_input.is_none()
            })
        {
            tray.drain_worker_events();
            thread::sleep(Duration::from_millis(1));
        }
        // The protection learns which displays are in use as it ticks.
        tick();
        tray.protector().look();
        tray
    }

    struct NoCapture;

    impl CaptureNative for NoCapture {
        fn start(&mut self) -> Result<(), String> {
            Err("the screenshots never capture".to_owned())
        }

        fn stop(&mut self) {}

        fn take(&mut self) -> Vec<CaptureInput> {
            Vec::new()
        }
    }

    fn look() -> Look {
        if cfg!(target_os = "macos") {
            Look::macos(Accent::MACOS_DEFAULT)
        } else {
            Look::windows_11(Accent::WINDOWS_DEFAULT)
        }
    }

    struct Popup {
        content: PopupContent,
        protection: Option<ProtectionSection>,
        awake: KeepAwake,
        height: f32,
    }

    impl App for Popup {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.height = popup::show(
                ui,
                &look(),
                &self.content,
                self.protection.as_ref(),
                &self.awake,
                &mut false,
            )
            .content_height;
        }
    }

    struct Settings {
        tray: Tray,
        window: SettingsWindow,
    }

    impl App for Settings {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.window.ui(ui, &look(), &mut self.tray, &mut NoCapture);
        }
    }

    fn setup(theme: Theme, width: f32, height: f32) -> Setup {
        Setup::new()
            .size(width, height)
            .scale(SCALE)
            .theme(theme)
            .fonts(look().font_set())
    }

    fn render_popup(theme: Theme) -> Harness<Popup> {
        let width = look().sizes.popup_width;
        let tray = tray();
        let popup = || Popup {
            content: popup_content(tray.popup(), tray.settings().registrations()),
            protection: protection_section(&tray.protector().status()),
            awake: tray.keep_awake(),
            height: 0.0,
        };
        // Lay the popup out tall once, then render it at the height it asks
        // for, as the tray does.
        let mut probe = Harness::with(setup(theme, width, 2000.0), popup());
        probe.frame();
        probe.frame();
        let height = probe.app.height.ceil();
        let mut harness = Harness::with(setup(theme, width, height), popup());
        harness.frame();
        harness.settle();
        harness
    }

    fn render_settings(theme: Theme) -> Harness<Settings> {
        let width = look().sizes.settings_window.0;
        let mut harness = Harness::with(
            setup(theme, width, SETTINGS_HEIGHT),
            Settings {
                tray: tray(),
                window: SettingsWindow::new(),
            },
        );
        harness.frame();
        harness.settle();
        harness
    }

    fn save<A: App>(harness: &Harness<A>, path: &Path) -> Result<(), String> {
        let snapshot = harness.snapshot();
        let rgba = snapshot
            .pixels
            .iter()
            .flat_map(|&pixel| {
                let [_, red, green, blue] = pixel.to_be_bytes();
                [red, green, blue, 0xff]
            })
            .collect::<Vec<_>>();
        let png = Bitmap::from_rgba(snapshot.width, snapshot.height, rgba)
            .as_ref()
            .and_then(ClipboardImage::from_bitmap)
            .ok_or("the snapshot is empty")?
            .into_png();
        fs::write(path, png)
            .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
        println!(
            "{} ({}x{})",
            path.display(),
            snapshot.width,
            snapshot.height
        );
        Ok(())
    }

    pub fn render_all(directory: &Path) -> Result<(), String> {
        fs::create_dir_all(directory)
            .map_err(|error| format!("failed to create {}: {error}", directory.display()))?;
        let (light, dark) = look().themes();
        for (name, theme) in [("light", light), ("dark", dark)] {
            save(
                &render_popup(theme),
                &directory.join(format!("popup-{name}.png")),
            )?;
            save(
                &render_settings(theme),
                &directory.join(format!("settings-{name}.png")),
            )?;
        }
        Ok(())
    }
}
