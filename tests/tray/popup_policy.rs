use monitor_automation::tray::popup_policy::{
    PopupToggleAction, RecentDeactivation, Trigger, popup_toggle_action,
};
use std::time::{Duration, Instant};

#[test]
fn tray_activation_toggles_without_reopening_after_click_deactivation() {
    for trigger in [Trigger::Click, Trigger::Keyboard] {
        assert_eq!(
            popup_toggle_action(true, false, trigger),
            PopupToggleAction::Hide
        );
        assert_eq!(
            popup_toggle_action(false, false, trigger),
            PopupToggleAction::Show
        );
        assert_eq!(
            popup_toggle_action(false, true, trigger),
            PopupToggleAction::RemainHidden
        );
    }
}

#[test]
fn a_double_click_leaves_the_popup_shown_even_after_its_press_took_the_focus() {
    let double = Trigger::DoubleClick;
    assert_eq!(
        popup_toggle_action(false, true, double),
        PopupToggleAction::Show
    );
    assert_eq!(
        popup_toggle_action(true, false, double),
        PopupToggleAction::RemainShown
    );
}

#[test]
fn only_a_deactivation_within_the_double_click_time_suppresses_one_reopen() {
    let double_click = Duration::from_millis(700);
    let deactivated = Instant::now();
    let mut recent = RecentDeactivation::new(double_click);
    assert!(!recent.take(deactivated));

    recent.record(deactivated);
    assert!(recent.take(deactivated + Duration::from_millis(650)));
    assert!(
        !recent.take(deactivated + Duration::from_millis(650)),
        "a deactivation suppresses only the next activation"
    );

    recent.record(deactivated);
    assert!(!recent.take(deactivated + Duration::from_millis(750)));
}
