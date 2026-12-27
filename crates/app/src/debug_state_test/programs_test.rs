//! The programs that the debugged one starts.

use super::attaching_test::awaiting_program;
use super::*;

#[test]
fn of_the_programs_a_run_starts_one_that_paused_is_shown_and_then_the_next() {
    let mut state = awaiting_program(0);
    let run = state.run.as_mut().unwrap();
    run.adapter = test_support::languages().debug_adapter_of("python").unwrap().clone();
    run.adapter_address = None;
    let frames = json!([{ "id": 1, "name": "double", "line": 6, "runs_on": true, "source": { "name": "pool.py", "path": "/p/pool.py" } }]);
    let adapters = ["one", "two"].map(|name| (name, agreeable_adapter(frames.clone())));
    for (name, (port, _)) in &adapters {
        state.open_child(None, json!({ "name": name, "connect": { "host": "127.0.0.1", "port": port } }));
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    let poll_until = |state: &mut DebugState, done: &dyn Fn(&DebugState) -> bool| {
        while !done(state) {
            state.poll(test_support::languages(), std::iter::empty());
            assert!(Instant::now() < deadline, "{:?}", state.status());
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    poll_until(&mut state, &|state| state.is_paused() && state.others_paused() == 1);
    let first = state.child_program().unwrap().to_string();
    assert_eq!(state.call_stack()[0].name, "double");
    state.step_over();
    poll_until(&mut state, &|state| state.is_paused());
    assert_eq!(state.child_program(), Some(first.as_str()), "a step stays in its program");
    // While it runs on the other one is there to see.
    state.continue_();
    poll_until(&mut state, &|state| state.child_program().is_some_and(|name| name != first));
    assert!(state.is_paused());

    // One that fails is no end to the run.
    state.phase = Phase::Failed("gone".to_string());
    state.poll(test_support::languages(), std::iter::empty());
    assert_eq!(state.child_program(), Some(first.as_str()));
    assert_eq!(state.take_failure(), None);

    state.stop();
    assert_eq!((state.status(), state.child_program(), state.others.len()), (DebugStatus::Idle, None, 0));
    let (_, (_, asked)) = adapters.iter().find(|(name, _)| *name == first).unwrap();
    let told = std::iter::from_fn(|| asked.recv_timeout(Duration::from_secs(5)).ok());
    assert!(told.into_iter().any(|(command, _)| command == "disconnect"));
}
