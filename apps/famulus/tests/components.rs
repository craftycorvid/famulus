// SPDX-License-Identifier: GPL-3.0-or-later
//! The window's Slint components on Slint's testing backend, with no display:
//! each simple kind's control is found by its setting's label and used as a
//! person would, and the battery glyph follows the level (spec m2-ui-shell,
//! criteria 10 and 11).

use famulus::{ControlKind, DeviceRowData, MainWindow, SettingRowData};
use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

/// What the window's callbacks were called with.
#[derive(Debug, Clone, PartialEq)]
enum Called {
    Toggled(String, bool),
    Chose(String, i32),
    Slid(String, f32),
    Entered(String, String),
    Acted(String),
}

fn row(id: &str, label: &str, kind: ControlKind) -> SettingRowData {
    SettingRowData {
        id: id.into(),
        label: label.into(),
        kind,
        enabled: true,
        has_value: true,
        ..Default::default()
    }
}

fn strings(items: &[&str]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .iter()
            .map(|s| SharedString::from(*s))
            .collect::<Vec<_>>(),
    ))
}

/// A window showing one row of each simple kind, recording its callbacks.
fn page() -> (MainWindow, Rc<RefCell<Vec<Called>>>) {
    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(1000.0, 800.0));
    let mut rate = row("rate", "Report rate", ControlKind::Choice);
    rate.choices = strings(&["500 Hz", "1000 Hz"]);
    rate.choice_index = 1;
    let mut sidetone = row("sidetone", "Sidetone", ControlKind::Range);
    (
        sidetone.minimum,
        sidetone.maximum,
        sidetone.step,
        sidetone.value,
    ) = (0.0, 128.0, 1.0, 40.0);
    let mut name = row("name", "Name", ControlKind::Text);
    name.text = "desk".into();
    let mut locked = row("dpi", "Sensitivity", ControlKind::Toggle);
    locked.enabled = false;
    window.set_connected(true);
    window.set_has_page(true);
    window.set_rows(ModelRc::new(VecModel::from(vec![
        row("hires", "High resolution", ControlKind::Toggle),
        rate,
        sidetone,
        name,
        row("rainbow", "Rainbow", ControlKind::Action),
        locked,
    ])));
    let calls = Rc::new(RefCell::new(Vec::new()));
    let c = calls.clone();
    window.on_toggled(move |id, on| c.borrow_mut().push(Called::Toggled(id.into(), on)));
    let c = calls.clone();
    window.on_chose(move |id, index| c.borrow_mut().push(Called::Chose(id.into(), index)));
    let c = calls.clone();
    window.on_slid(move |id, value| c.borrow_mut().push(Called::Slid(id.into(), value)));
    let c = calls.clone();
    window.on_entered(move |id, text| c.borrow_mut().push(Called::Entered(id.into(), text.into())));
    let c = calls.clone();
    window.on_acted(move |id| c.borrow_mut().push(Called::Acted(id.into())));
    window.show().unwrap();
    (window, calls)
}

/// The control a setting's label names. The label's own text is labelled
/// too, for screen readers; the control is the element that isn't text.
fn control(window: &MainWindow, label: &str) -> ElementHandle {
    ElementHandle::find_by_accessible_label(window, label)
        .find(|e| e.accessible_role() != Some(AccessibleRole::Text))
        .unwrap_or_else(|| panic!("no control labelled {label:?}"))
}

/// What a frame does after the models change: the list takes the new rows,
/// then the markup's change handlers run.
fn frame(window: &MainWindow) {
    let _ = ElementHandle::find_by_element_type_name(window, "SettingRow").count();
    slint::platform::update_timers_and_animations();
}

fn taken(calls: &Rc<RefCell<Vec<Called>>>) -> Vec<Called> {
    std::mem::take(&mut *calls.borrow_mut())
}

#[test]
fn a_switch_calls_back_with_its_setting_and_state() {
    let (window, calls) = page();
    control(&window, "High resolution").invoke_accessible_default_action();
    assert_eq!(taken(&calls), [Called::Toggled("hires".into(), true)]);
}

#[test]
fn a_choice_calls_back_with_its_index() {
    let (window, calls) = page();
    let combo = control(&window, "Report rate");
    assert_eq!(combo.accessible_value().as_deref(), Some("1000 Hz"));
    combo.invoke_accessible_expand_action();
    let item = ElementHandle::find_by_accessible_label(&window, "500 Hz")
        .next()
        .expect("the choice in the open list");
    item.mock_single_click(PointerEventButton::Left);
    assert_eq!(taken(&calls), [Called::Chose("rate".into(), 0)]);
}

#[test]
fn a_choice_without_a_value_says_so_and_stays_unset_when_its_row_changes() {
    let (window, _) = page();
    let rows = window.get_rows();
    let mut unset = rows.row_data(1).unwrap();
    (unset.choice_index, unset.has_value) = (-1, false);
    rows.set_row_data(1, unset.clone());
    frame(&window);
    let combo = control(&window, "Report rate");
    assert_eq!(combo.accessible_value().as_deref(), Some(""));
    assert!(
        ElementHandle::find_by_accessible_label(&window, "Not set")
            .next()
            .is_some(),
        "the empty choice says it's not set"
    );
    // The row changes (it went pending, or offline) with a new list of the
    // same choices: it still shows no choice.
    unset.pending = true;
    unset.choices = strings(&["500 Hz", "1000 Hz"]);
    rows.set_row_data(1, unset);
    frame(&window);
    assert_eq!(
        control(&window, "Report rate")
            .accessible_value()
            .as_deref(),
        Some("")
    );
}

#[test]
fn a_slider_calls_back_once_on_release_and_not_while_dragged() {
    let (window, calls) = page();
    let slider = control(&window, "Sidetone");
    let (at, size) = (slider.absolute_position(), slider.size());
    let start = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let end = LogicalPosition::new(start.x + size.width / 4.0, start.y);
    let w = window.window();
    w.dispatch_event(WindowEvent::PointerPressed {
        position: start,
        button: PointerEventButton::Left,
    });
    w.dispatch_event(WindowEvent::PointerMoved { position: end });
    assert_eq!(taken(&calls), [], "nothing while dragging");
    w.dispatch_event(WindowEvent::PointerReleased {
        position: end,
        button: PointerEventButton::Left,
    });
    let released = taken(&calls);
    assert!(
        matches!(released.as_slice(), [Called::Slid(id, v)] if id == "sidetone" && *v > 40.0),
        "{released:?}"
    );
    // A keyboard or accessibility step writes too.
    slider.set_accessible_value("64");
    assert_eq!(taken(&calls), [Called::Slid("sidetone".into(), 64.0)]);
}

#[test]
fn a_text_field_calls_back_on_enter_only() {
    let (window, calls) = page();
    let field = control(&window, "Name");
    assert_eq!(field.accessible_value().as_deref(), Some("desk"));
    field.mock_single_click(PointerEventButton::Left);
    field.set_accessible_value("den");
    assert_eq!(taken(&calls), [], "typing sends nothing");
    let w = window.window();
    w.dispatch_event(WindowEvent::KeyPressed {
        text: Key::Return.into(),
    });
    w.dispatch_event(WindowEvent::KeyReleased {
        text: Key::Return.into(),
    });
    assert_eq!(
        taken(&calls),
        [Called::Entered("name".into(), "den".into())]
    );
}

#[test]
fn an_action_calls_back_when_clicked() {
    let (window, calls) = page();
    control(&window, "Rainbow").invoke_accessible_default_action();
    assert_eq!(taken(&calls), [Called::Acted("rainbow".into())]);
}

#[test]
fn a_disabled_row_cannot_be_used() {
    let (window, calls) = page();
    let locked = control(&window, "Sensitivity");
    assert_eq!(locked.accessible_enabled(), Some(false));
    locked.invoke_accessible_default_action();
    assert_eq!(taken(&calls), []);
}

fn device(id: &str, level: i32, known: bool, charging: bool) -> DeviceRowData {
    DeviceRowData {
        id: id.into(),
        name: id.into(),
        online: true,
        has_battery: true,
        battery_known: known,
        battery_level: level,
        charging,
        ..Default::default()
    }
}

fn part(glyph: &ElementHandle, id: &str) -> Option<ElementHandle> {
    glyph.query_descendants().match_id(id).find_first()
}

#[test]
fn the_battery_glyph_follows_the_level_and_marks_charging_and_unknown() {
    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(1000.0, 800.0));
    window.set_connected(true);
    window.set_devices(ModelRc::new(VecModel::from(vec![
        device("empty", 0, true, false),
        device("half", 50, true, false),
        device("full", 100, true, false),
        device("charging", 50, true, true),
        device("unknown", 0, false, false),
    ])));
    window.show().unwrap();
    let glyph = |name: &str| control(&window, &format!("{name} battery"));
    let fill =
        |name: &str| part(&glyph(name), "BatteryGlyph::fill").map_or(0.0, |f| f.size().width);

    assert_eq!(glyph("half").accessible_value().as_deref(), Some("50%"));
    assert_eq!(
        glyph("unknown").accessible_value().as_deref(),
        Some("unknown")
    );
    assert_eq!(
        glyph("charging").accessible_description().as_deref(),
        Some("charging")
    );
    assert_eq!(fill("empty"), 0.0);
    assert!(fill("full") > 0.0);
    assert!(
        (fill("half") - fill("full") / 2.0).abs() <= 1.0,
        "half fills half"
    );
    assert_eq!(fill("unknown"), 0.0);
    for name in ["empty", "half", "full", "unknown"] {
        assert!(part(&glyph(name), "BatteryGlyph::bolt").is_none(), "{name}");
    }
    assert!(part(&glyph("charging"), "BatteryGlyph::bolt").is_some());
    assert!(part(&glyph("unknown"), "BatteryGlyph::unknown").is_some());
    assert!(part(&glyph("half"), "BatteryGlyph::unknown").is_none());
}

#[test]
fn asked_to_show_a_hidden_window_shows_it() {
    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().unwrap();
    window.show().unwrap();
    window.hide().unwrap();
    assert!(!window.window().is_visible());
    famulus::instance::present(window.window());
    assert!(window.window().is_visible());
}
