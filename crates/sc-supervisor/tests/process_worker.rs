use sc_supervisor::{ProcessWorker, Worker};
use std::time::Duration;

#[test]
fn child_process_transform_is_isolated_and_bounded() {
    let executable = env!("CARGO_BIN_EXE_sc-reference-worker");
    let worker = ProcessWorker::new(executable, Duration::from_secs(2));
    let input = b"immutable-authoritative-input";
    let snapshot = input.to_vec();
    let output = worker.execute(input, 0x5a).unwrap();
    assert_eq!(input, snapshot.as_slice());
    assert_eq!(output, input.iter().map(|b| b ^ 0x5a).collect::<Vec<_>>());
}

#[test]
fn hanging_child_is_terminated_at_deadline() {
    let executable = env!("CARGO_BIN_EXE_sc-hanging-worker");
    let worker = ProcessWorker::new(executable, Duration::from_millis(30));
    let error = worker.execute(b"input", 1).unwrap_err();
    assert!(error.contains("deadline exceeded"));
}
