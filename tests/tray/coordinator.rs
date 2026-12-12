use crate::support::{DISPLAYPORT, World, monitor_id, summary, usb_c};
use monitor_automation::{
    config::Config,
    tray::worker::{WorkerCommand, WorkerEvent},
};
#[test]
fn opening_keeps_cached_structure_with_cleared_markers_and_schedules_one_generation() {
    let world = World::new(Ok(Config::default()));
    let mut coordinator = world.coordinator();
    assert!(matches!(
        world.commands.borrow().as_slice(),
        [WorkerCommand::Refresh { generation: 1, .. }]
    ));
    world.events.borrow_mut().extend([
        WorkerEvent::Structure {
            generation: 1,
            monitors: vec![summary("ONE")],
        },
        WorkerEvent::InputRead {
            generation: 1,
            operation: 1,
            monitor_id: monitor_id("ONE"),
            result: Ok(DISPLAYPORT),
        },
    ]);
    assert!(coordinator.drain_worker_events());

    coordinator.open_popup().expect("open popup");

    assert_eq!(world.generation(), 2);
    let popup = coordinator.popup();
    assert_eq!(popup.monitors().len(), 1);
    assert_eq!(popup.monitors()[0].current_input, None);
    assert!(matches!(
        world.commands.borrow().last(),
        Some(WorkerCommand::Refresh { generation: 2, operations })
            if operations.get(&monitor_id("ONE")) == Some(&2)
    ));
}

#[test]
fn worker_events_change_state_only_for_the_matching_generation_and_operation() {
    let world = World::new(Ok(Config::default()));
    let mut coordinator = world.coordinator();
    world.connect(&mut coordinator, &["ONE"]);
    coordinator.open_popup().unwrap();

    world.events.borrow_mut().extend([
        WorkerEvent::InputRead {
            generation: 1,
            operation: 1,
            monitor_id: monitor_id("ONE"),
            result: Ok(usb_c()),
        },
        WorkerEvent::InputRead {
            generation: 2,
            operation: 1,
            monitor_id: monitor_id("ONE"),
            result: Ok(usb_c()),
        },
    ]);
    assert!(!coordinator.drain_worker_events());

    world.events.borrow_mut().push_back(WorkerEvent::InputRead {
        generation: 2,
        operation: 2,
        monitor_id: monitor_id("ONE"),
        result: Ok(DISPLAYPORT),
    });
    assert!(coordinator.drain_worker_events());
    assert_eq!(
        coordinator.popup().monitors()[0].current_input,
        Some(DISPLAYPORT)
    );
}

#[test]
fn set_input_targets_a_stable_id_and_applies_the_matching_read_back() {
    let world = World::new(Ok(Config::default()));
    let mut coordinator = world.coordinator();
    world.connect(&mut coordinator, &["ONE"]);
    coordinator.open_popup().unwrap();

    coordinator
        .set_input(monitor_id("ONE"), usb_c().name())
        .expect("set input");
    assert_eq!(coordinator.popup().monitors()[0].current_input, None);
    let (generation, operation) = match world.commands.borrow().last().unwrap() {
        WorkerCommand::SetInput {
            generation,
            operation,
            monitor_id: target,
            input,
        } if target == &monitor_id("ONE") && *input == usb_c().name() => (*generation, *operation),
        command => panic!("unexpected command: {command:?}"),
    };

    world
        .events
        .borrow_mut()
        .push_back(WorkerEvent::SetReadBack {
            generation,
            operation,
            monitor_id: monitor_id("ONE"),
            result: Ok(usb_c()),
        });
    assert!(coordinator.drain_worker_events());
    assert_eq!(
        coordinator.popup().monitors()[0].current_input,
        Some(usb_c())
    );
}

#[test]
fn shutdown_stops_the_worker() {
    let world = World::new(Ok(Config::default()));
    let coordinator = world.coordinator();

    coordinator.shutdown();

    assert!(*world.shut_down.borrow());
}
