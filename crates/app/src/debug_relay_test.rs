use super::*;

fn connect(port: u16) -> TcpStream {
    let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("the relay listens");
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    stream
}

fn accepted(relay: &DebugRelay) -> u16 {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(port) = relay.accept_program().unwrap() {
            return port;
        }
        assert!(Instant::now() < deadline, "the program's connection never arrived");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn assert_carries(from: &mut TcpStream, to: &mut TcpStream, text: &[u8]) {
    from.write_all(text).unwrap();
    let mut received = vec![0; text.len()];
    to.read_exact(&mut received).unwrap();
    assert_eq!(received, text);
}

#[test]
fn nothing_is_reported_before_a_program_connects() {
    assert_eq!(DebugRelay::listen().unwrap().accept_program().unwrap(), None);
}

#[test]
fn bytes_pass_both_ways_between_the_program_and_the_adapter() {
    let relay = DebugRelay::listen().unwrap();
    let mut program = connect(relay.port());
    let mut adapter = connect(accepted(&relay));

    assert_carries(&mut adapter, &mut program, b"JDWP-Handshake");
    assert_carries(&mut program, &mut adapter, b"JDWP-Handshake");
}

#[test]
fn a_program_is_joined_to_an_adapter_that_waits_for_it() {
    let relay = DebugRelay::listen().unwrap();
    let adapters = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = adapters.local_addr().unwrap().port();
    assert!(!relay.hand_program_to(port).unwrap(), "there is none yet");

    let mut program = connect(relay.port());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !relay.hand_program_to(port).unwrap() {
        assert!(Instant::now() < deadline, "the program's connection never arrived");
        std::thread::sleep(Duration::from_millis(5));
    }
    let (mut adapter, _) = adapters.accept().unwrap();
    assert_carries(&mut adapter, &mut program, b"hello");
    assert_carries(&mut program, &mut adapter, b"hello");
    drop(adapter);
    assert_eq!(program.read(&mut [0; 1]).unwrap(), 0, "the program does not wait for one that is gone");
}

#[test]
fn either_side_closing_closes_the_other() {
    let relay = DebugRelay::listen().unwrap();
    for program_closes in [true, false] {
        let program = connect(relay.port());
        let adapter = connect(accepted(&relay));
        let (closing, mut other) = if program_closes { (program, adapter) } else { (adapter, program) };
        drop(closing);
        assert_eq!(other.read(&mut [0; 1]).unwrap(), 0, "program_closes: {program_closes}");
    }
}

#[test]
fn a_second_program_gets_an_adapter_port_of_its_own() {
    let relay = DebugRelay::listen().unwrap();
    let mut first = connect(relay.port());
    let mut first_adapter = connect(accepted(&relay));
    let mut second = connect(relay.port());
    let mut second_adapter = connect(accepted(&relay));

    assert_carries(&mut first_adapter, &mut first, b"one");
    assert_carries(&mut second_adapter, &mut second, b"two");
}
