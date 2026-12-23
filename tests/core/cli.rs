//! The commands as a user runs them: arguments in, output and exit code out.

use crate::support::{
    CAPABILITIES, NAMES_USB_C, NO_INPUT_LIST, Panel, config_store, panel_profile, profiles_file,
};
use monitor_automation::{
    app::{AMBIGUOUS_HANDLE, DUPLICATED, DdcOperation, NO_DDC_RESPONSE, NOT_IN_USE},
    cli::run,
    config::ConfigStore,
    monitor::{DdcError, DetectedMonitor, NoHandle},
};
use std::fmt::Display;
use tempfile::TempDir;

/// The program with its own empty configuration.
struct Cli {
    folder: TempDir,
    store: ConfigStore,
}

impl Cli {
    fn new() -> Self {
        let (folder, store) = config_store();
        Self { folder, store }
    }

    /// Runs a command with `panels` connected. It may look for them once.
    fn run(&self, panels: &[&Panel], args: &[&str]) -> Invocation {
        let mut monitors = Some(panels.iter().map(|panel| panel.detected()).collect());
        self.run_on(args, || {
            Ok::<_, String>(monitors.take().expect("one enumeration"))
        })
    }

    /// Runs a command that has no need to look for monitors.
    fn run_offline(&self, args: &[&str]) -> Invocation {
        self.run_on(args, || -> Result<_, String> {
            panic!("{args:?} must not enumerate monitors")
        })
    }

    fn run_on<E: Display>(
        &self,
        args: &[&str],
        mut enumerate: impl FnMut() -> Result<Vec<DetectedMonitor>, E>,
    ) -> Invocation {
        let args = std::iter::once("monitor-automation").chain(args.iter().copied());
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = run(args, &self.store, &mut enumerate, &mut stdout, &mut stderr);
        Invocation {
            code,
            stdout: String::from_utf8(stdout).expect("stdout UTF-8"),
            stderr: String::from_utf8(stderr).expect("stderr UTF-8"),
        }
    }

    fn set_alias(&self, panel: &Panel, alias: &str) {
        self.run_offline(&["alias", "set", panel.id().as_str(), alias])
            .success();
    }

    fn has_alias(&self, alias: &str) -> bool {
        let config = self.store.load().expect("config");
        config.resolve_alias(alias).is_some()
    }

    fn write_profiles(&self, contents: &str) {
        std::fs::write(self.folder.path().join("profiles.ron"), contents).expect("write profiles");
    }
}

#[derive(Debug)]
struct Invocation {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Invocation {
    /// The output of a command that worked and had nothing to complain about.
    #[track_caller]
    fn success(self) -> String {
        assert_eq!((self.code, self.stderr.as_str()), (0, ""), "{self:?}");
        self.stdout
    }

    /// The error of a command that ended with `code` and printed nothing else.
    #[track_caller]
    fn failure(self, code: i32) -> String {
        assert_eq!((self.code, self.stdout.as_str()), (code, ""), "{self:?}");
        self.stderr
    }
}

#[track_caller]
fn assert_contains(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "{part:?} is in {text:?}");
    }
}

/// The line of a list that is about the monitor `id`.
#[track_caller]
fn row<'a>(list: &'a str, id: &str) -> &'a str {
    list.lines()
        .find(|line| line.starts_with(id))
        .unwrap_or_else(|| panic!("{id} is listed: {list}"))
}

/// What Windows reports for a display that doesn't answer on the I2C bus.
const I2C_TRANSMIT_FAILED: u32 = 0xC026_2582;
const RAW_I2C_FAILURE: &str = "GetCapabilitiesStringLength failed: synthetic I2C failure";

/// A monitor that doesn't answer DDC/CI at all.
fn silent_panel(serial: &str) -> Panel {
    Panel::new(serial).failing(DdcError::with_code(RAW_I2C_FAILURE, I2C_TRANSMIT_FAILED))
}

const RAW_BUS_FAILURE: &str = "synthetic bus failure";

/// A monitor whose DDC/CI calls fail for another reason.
fn broken_panel(serial: &str) -> Panel {
    Panel::new(serial).failing(DdcError::with_code(RAW_BUS_FAILURE, 0x8000_4005))
}

/// What `probe --porcelain` says about any [`Panel::new`], whether or not it
/// can be reached.
const PROBED_IDENTITY: [&str; 4] = [
    "\tmanufacturer=SYN\t",
    "\tproduct=0x0001\t",
    "\tmodel=PANEL\t",
    "\tconnection=DisplayPort\t",
];

#[test]
fn an_alias_is_kept_listed_and_removed_without_enumerating() {
    let cli = Cli::new();
    let id = "AUS-XG32UCWMG-SYNTHETIC";

    cli.run_offline(&["alias", "set", id, "Asus"]).success();
    assert_eq!(
        cli.run_offline(&["--porcelain", "alias", "list"]).success(),
        format!("Asus\t{id}\n")
    );
    assert_eq!(
        cli.run_offline(&["alias", "list"]).success(),
        format!("ALIAS  MONITOR ID\nAsus   {id}\n")
    );

    cli.run_offline(&["alias", "remove", "Asus"]).success();
    assert!(!cli.has_alias("Asus"));
}

#[test]
fn list_for_scripts_starts_each_row_with_the_alias_or_else_the_stable_id() {
    let cli = Cli::new();
    let (desk, side) = (Panel::new("DESK"), Panel::new("SIDE"));
    cli.set_alias(&desk, "desk");

    let listed = cli.run(&[&desk, &side], &["list", "--porcelain"]).success();

    let rest = "model=PANEL\tinputs=displayport-1,hdmi-1,input-0x1b\tddc=available\t\
                connection=DisplayPort";
    assert_eq!(
        listed,
        format!("desk\t{rest}\n{side}\t{rest}\n", side = side.id())
    );
}

#[test]
fn get_for_scripts_names_the_input_from_the_low_byte_and_shows_the_raw_value() {
    let panel = Panel::new("ONE").showing(0x010f);
    let id = panel.id().to_string();

    let get = Cli::new().run(&[&panel], &["get", &id, "--porcelain"]);

    assert_eq!(
        get.success(),
        format!("{id}\tinput=displayport-1\traw=0x010f\n")
    );
}

#[test]
fn probe_tells_an_unreadable_input_list_from_one_not_reported() {
    for (capabilities, expected) in [
        ("(prot(monitor)vcp(10 60(0F 1G)))", "\tinputs=unreadable\t"),
        (NO_INPUT_LIST, "\tinputs=-\t"),
    ] {
        let panel = Panel::new("ONE").reporting(capabilities);
        let probe = Cli::new().run(&[&panel], &["probe", panel.id().as_str(), "--porcelain"]);
        assert_contains(&probe.success(), &[expected]);
    }
}

#[test]
fn probe_for_scripts_prints_everything_a_profile_entry_needs() {
    let panel = Panel::new("ONE");

    let probe = Cli::new()
        .run(&[&panel], &["--porcelain", "probe", panel.id().as_str()])
        .success();

    assert_contains(&probe, &PROBED_IDENTITY);
    assert_contains(
        &probe,
        &[
            "\treported=0x0F,0x11,0x1B\t",
            "\tcurrent=0x0F\t",
            "\tinputs=displayport-1,hdmi-1,input-0x1b\t",
        ],
    );
}

#[test]
fn a_display_that_doesnt_answer_ddc_ci_is_explained_before_the_raw_error() {
    let panel = silent_panel("ONE");
    let id = panel.id().to_string();

    for (args, code) in [
        (vec!["list", "--porcelain"], 0),
        (vec!["get", &id], 1),
        (vec!["set", &id, "hdmi-1"], 1),
    ] {
        let result = Cli::new().run(&[&panel], &args);

        assert_eq!(result.code, code, "{args:?}: {result:?}");
        let plain = result.stderr.find(NO_DDC_RESPONSE);
        let raw = result.stderr.find(RAW_I2C_FAILURE);
        assert!(
            plain.is_some() && raw.is_some() && plain < raw,
            "{args:?}: {result:?}"
        );
        assert!(!result.stdout.contains(RAW_I2C_FAILURE), "{result:?}");
    }
}

#[test]
fn list_for_scripts_names_a_failed_input_read_in_plain_words() {
    let (broken, silent) = (broken_panel("BROKEN"), silent_panel("SILENT"));

    let listed = Cli::new().run(&[&broken, &silent], &["list", "--porcelain"]);

    assert_eq!(listed.code, 0, "{listed:?}");
    for (panel, reason) in [
        (&broken, DdcOperation::ReadCapabilities.failed()),
        (&silent, NO_DDC_RESPONSE),
    ] {
        assert_contains(
            row(&listed.stdout, panel.id().as_str()),
            &[&format!("\tinputs=error:{reason}\t")],
        );
    }
    assert_contains(&listed.stderr, &[RAW_BUS_FAILURE]);
}

#[test]
fn probe_of_a_display_that_doesnt_answer_still_prints_its_identity() {
    let panel = silent_panel("ONE");
    let id = panel.id().to_string();

    let probe = Cli::new().run(&[&panel], &["probe", &id, "--porcelain"]);

    assert_eq!(probe.code, 1, "{probe:?}");
    assert!(probe.stdout.starts_with(&format!("{id}\t")), "{probe:?}");
    assert_contains(&probe.stdout, &PROBED_IDENTITY);
    assert_contains(
        &probe.stdout,
        &[
            &format!("\tcurrent=error:{NO_DDC_RESPONSE}\t"),
            &format!("\tcapabilities=error:{NO_DDC_RESPONSE}\n"),
        ],
    );
    assert_contains(&probe.stderr, &[RAW_I2C_FAILURE]);
}

#[test]
fn a_display_without_ddc_ci_access_is_listed_and_says_why_it_cant_switch_while_others_work() {
    let cli = Cli::new();
    let other = Panel::new("OTHER");
    let other_id = other.id().to_string();
    for (reason, ddc, why) in [
        (NoHandle::NotInUse, "not-in-use", NOT_IN_USE),
        (NoHandle::Mirrored, "duplicated", DUPLICATED),
        (NoHandle::Ambiguous, "ambiguous", AMBIGUOUS_HANDLE),
        (
            NoHandle::Unavailable(DdcError::new("no physical monitor")),
            "error:no physical monitor",
            NO_DDC_RESPONSE,
        ),
    ] {
        let panel = Panel::new("ONE").without_handle(reason);
        let id = panel.id().to_string();
        let run = |args: &[&str]| cli.run(&[&other, &panel], args);

        let listed = run(&["list", "--porcelain"]).success();
        let expected = format!("\tinputs=-\tddc={ddc}\tconnection=DisplayPort");
        assert!(row(&listed, &id).ends_with(&expected), "{listed}");
        assert_contains(row(&listed, &other_id), &["\tddc=available\t"]);

        assert_contains(&run(&["get", &id]).failure(1), &[why]);
        assert_contains(&run(&["set", &id, "hdmi-1"]).failure(1), &[why]);

        let probe = run(&["probe", &id, "--porcelain"]);
        assert_contains(&probe.stdout, &PROBED_IDENTITY);
        assert_eq!(
            probe.stderr.matches(why).count(),
            1,
            "the reason is given once: {probe:?}"
        );

        run(&["get", &other_id]).success();
    }
}

#[test]
fn a_user_profiles_file_beside_the_config_names_the_monitor_inputs() {
    let cli = Cli::new();
    cli.write_profiles(&profiles_file(&panel_profile(NAMES_USB_C)));
    let panel = Panel::new("ONE");

    let listed = cli.run(&[&panel], &["list", "--porcelain"]).success();
    assert_contains(&listed, &["\tinputs=displayport-1,hdmi-1,usb-c\t"]);

    cli.run(&[&panel], &["set", panel.id().as_str(), "usb-c"])
        .success();
    assert_eq!(panel.ddc().writes, [(0x60, 0x1b)]);
}

#[test]
fn a_bad_user_profiles_file_is_reported_without_failing_commands() {
    let cli = Cli::new();
    cli.write_profiles("this is not RON");
    let panel = Panel::new("ONE");

    let listed = cli.run(&[&panel], &["list", "--porcelain"]);

    assert_eq!(listed.code, 0, "{listed:?}");
    assert_contains(&listed.stderr, &["profiles.ron"]);
    assert_contains(
        &listed.stdout,
        &["\tinputs=displayport-1,hdmi-1,input-0x1b\t"],
    );
    cli.set_alias(&panel, "desk");
}

#[test]
fn an_ordinary_name_selects_its_monitor_ignoring_case() {
    let cli = Cli::new();
    for (alias, selector) in [("Asus", "asus"), ("Living room", "LIVING ROOM")] {
        let panel = Panel::new("ONE");
        cli.set_alias(&panel, alias);

        cli.run(&[&panel], &["set", selector, "hdmi-1"]).success();

        assert_eq!(panel.ddc().writes, [(0x60, 0x11)], "{selector}");
    }
}

#[test]
fn set_for_scripts_uses_the_explicit_monitor_id() {
    let panel = Panel::new("ONE");
    let id = panel.id().to_string();

    let set = Cli::new().run(&[&panel], &["set", &id, "input-0x1b", "--porcelain"]);

    assert_eq!(set.success(), format!("{id}\tinput=input-0x1b\n"));
    assert_eq!(panel.ddc().writes, [(0x60, 0x1b)]);
}

#[test]
fn an_input_the_monitor_does_not_report_is_a_usage_error_naming_its_inputs() {
    let panel = Panel::new("ONE");

    let error = Cli::new()
        .run(&[&panel], &["set", panel.id().as_str(), "hdmi-2"])
        .failure(2);

    assert_contains(&error, &["'hdmi-2'", "displayport-1, hdmi-1, input-0x1b"]);
    assert!(panel.ddc().writes.is_empty());
}

#[test]
fn help_is_no_failure_and_describes_every_command() {
    let help = Cli::new().run_offline(&["--help"]).success();

    for command in ["list", "get", "set", "probe", "alias"] {
        let line = help
            .lines()
            .find(|line| line.trim_start().starts_with(command))
            .unwrap_or_else(|| panic!("{command} is listed: {help}"));
        assert!(line.split_whitespace().count() > 2, "{line:?}");
    }
}

#[test]
fn list_for_scripts_keeps_a_monitor_on_one_line_whatever_its_name_and_error_hold() {
    let mut named = Panel::new("ONE");
    named.identity.model_name = Some("Two\nlines\tand a tab".to_owned());
    let failed = Panel::new("TWO").without_handle(NoHandle::Unavailable(DdcError::new("a\nb")));

    let list = Cli::new()
        .run(&[&named, &failed], &["--porcelain", "list"])
        .success();

    assert_eq!(list.lines().count(), 2, "{list:?}");
    for line in list.lines() {
        assert_eq!(line.split('\t').count(), 5, "{line:?}");
    }
}

#[test]
fn malformed_input_name_is_a_usage_error_without_enumeration() {
    let error = Cli::new()
        .run_offline(&["set", "SYN-PANEL-ONE", "HDMI 1"])
        .failure(2);

    assert_contains(&error, &["invalid input name 'HDMI 1'"]);
}

#[test]
fn alias_target_must_be_a_stable_monitor_id() {
    let cli = Cli::new();

    let error = cli
        .run_offline(&["alias", "set", "not-a-stable-id", "desk"])
        .failure(2);

    assert_contains(&error, &["invalid stable monitor ID"]);
    assert!(!cli.has_alias("desk"));
}

#[test]
fn unknown_monitor_selector_is_a_usage_error() {
    let error = Cli::new()
        .run(&[&Panel::new("ONE")], &["get", "not-connected"])
        .failure(2);

    assert_contains(&error, &["unknown monitor or alias"]);
}

#[test]
fn enumeration_failure_is_a_runtime_error() {
    let error = Cli::new()
        .run_on(&["list"], || Err("enumeration failed"))
        .failure(1);

    assert_contains(&error, &["enumeration failed"]);
}

#[test]
fn list_is_a_table_aligned_by_display_width_with_the_current_input_marked() {
    let cli = Cli::new();
    let (desk, side) = (Panel::new("DESK"), silent_panel("SIDE"));
    // Three characters two columns wide each, so wider than they are long.
    cli.set_alias(&desk, "デスク");
    cli.set_alias(&side, "Side");

    assert_eq!(
        cli.run(&[&desk, &side], &["list"]).success(),
        "MONITOR  MODEL  CONNECTION   INPUTS\n\
         デスク   PANEL  DisplayPort  displayport-1 (current), hdmi-1, input-0x1b\n\
         Side     PANEL  DisplayPort  doesn't respond to DDC/CI\n"
    );
}

#[test]
fn list_leaves_the_current_input_unmarked_when_reading_it_fails() {
    let panel = Panel::new("ONE");
    panel.ddc().input = Err(DdcError::new("synthetic read failure"));

    let listed = Cli::new().run(&[&panel], &["list"]).success();

    assert!(
        listed.ends_with("  displayport-1, hdmi-1, input-0x1b\n"),
        "{listed}"
    );
    assert!(!listed.contains("(current)"), "{listed}");
}

#[test]
fn list_gives_a_short_reason_for_each_monitor_that_cant_switch() {
    let no_handle = NoHandle::Unavailable(DdcError::new("no physical monitor"));
    let expected = [
        (
            Panel::new("IDLE").without_handle(NoHandle::NotInUse),
            "not in use by Windows",
        ),
        (
            Panel::new("MIRROR").without_handle(NoHandle::Mirrored),
            "duplicated by Windows",
        ),
        (
            Panel::new("AMBIGUOUS").without_handle(NoHandle::Ambiguous),
            "Windows can't tell which connection is its own",
        ),
        (
            Panel::new("NOHANDLE").without_handle(no_handle),
            "doesn't respond to DDC/CI",
        ),
        (silent_panel("SILENT"), "doesn't respond to DDC/CI"),
        (
            broken_panel("BROKEN"),
            DdcOperation::ReadCapabilities.failed(),
        ),
        (
            Panel::new("NOLIST").reporting(NO_INPUT_LIST),
            "no input list",
        ),
    ];
    let panels = expected.iter().map(|(panel, _)| panel).collect::<Vec<_>>();

    let listed = Cli::new().run(&panels, &["list"]).success();

    for (panel, reason) in &expected {
        let row = row(&listed, panel.id().as_str());
        assert_eq!(row.rsplit("  ").next(), Some(*reason), "{listed}");
    }
}

#[test]
fn get_and_set_name_the_monitor_by_its_alias_or_else_its_stable_id() {
    let cli = Cli::new();
    let panel = Panel::new("ONE");
    let id = panel.id().to_string();
    let run = |args: &[&str]| cli.run(&[&panel], args).success();

    assert_eq!(run(&["get", &id]), format!("{id}: displayport-1\n"));

    cli.set_alias(&panel, "Asus");
    assert_eq!(run(&["get", &id]), "Asus: displayport-1\n");
    assert_eq!(
        run(&["set", "asus", "hdmi-1"]),
        "Asus: switched to hdmi-1\n"
    );
}

#[test]
fn probe_prints_one_aligned_field_per_line() {
    let panel = Panel::new("ONE");
    let id = panel.id().to_string();

    let probe = Cli::new().run(&[&panel], &["probe", &id]).success();

    let lines = probe.lines().collect::<Vec<_>>();
    for expected in [
        &format!("monitor:      {id}"),
        "manufacturer: SYN",
        "product:      0x0001",
        "model:        PANEL",
        "connection:   DisplayPort",
        "reported:     0x0F, 0x11, 0x1B",
        "current:      0x0F",
        "input-source: 0x010f",
        "maximum:      0x001b",
        "inputs:       displayport-1, hdmi-1, input-0x1b",
        &format!("capabilities: {CAPABILITIES}"),
    ] {
        assert!(lines.contains(&expected), "{expected}: {probe}");
    }
    assert_eq!(lines.len(), 11, "{probe}");
}
