use monitor_automation::tray::popup_policy::{
    PopupPoint, PopupRect, PopupSize, PopupToggleAction, RecentDeactivation, clamp_popup,
    popup_toggle_action,
};
use std::time::{Duration, Instant};

#[test]
fn tray_activation_toggles_without_reopening_after_click_deactivation() {
    assert_eq!(popup_toggle_action(true, false), PopupToggleAction::Hide);
    assert_eq!(popup_toggle_action(false, false), PopupToggleAction::Show);
    assert_eq!(
        popup_toggle_action(false, true),
        PopupToggleAction::RemainHidden
    );
}

#[test]
fn only_a_recent_deactivation_suppresses_one_reopen() {
    let deactivated = Instant::now();
    let mut recent = RecentDeactivation::default();
    assert!(!recent.take(deactivated));

    recent.record(deactivated);
    assert!(recent.take(deactivated + Duration::from_millis(100)));
    assert!(
        !recent.take(deactivated + Duration::from_millis(100)),
        "a deactivation suppresses only the next activation"
    );

    recent.record(deactivated);
    assert!(!recent.take(deactivated + Duration::from_secs(2)));
}

#[test]
fn popup_position_is_clamped_to_the_activation_monitors_work_area() {
    let work_area = PopupRect {
        left: 100,
        top: 50,
        right: 900,
        bottom: 650,
    };
    let size = PopupSize {
        width: 300,
        height: 200,
    };

    assert_eq!(
        clamp_popup(PopupPoint { x: 120, y: 70 }, size, work_area),
        PopupPoint { x: 100, y: 50 }
    );
    assert_eq!(
        clamp_popup(PopupPoint { x: 1_000, y: 800 }, size, work_area),
        PopupPoint { x: 600, y: 450 }
    );
}
