use super::*;

#[test]
fn enter_wakes_ctrl_c_stops_and_other_keys_keep_waiting() {
    assert_eq!(key_in(b"\r"), Some(Key::Wake));
    // A terminal that maps a carriage return to a newline.
    assert_eq!(key_in(b"\n"), Some(Key::Wake));
    assert_eq!(key_in(b"\x03"), Some(Key::Stop));
    assert_eq!(key_in(b"\x1c"), Some(Key::Stop));
    assert_eq!(key_in(b"q"), None);
    // An arrow key's escape sequence and a suspend key decide nothing.
    assert_eq!(key_in(b"\x1b[A\x1a"), None);
    // The first deciding key in what one read returns decides.
    assert_eq!(key_in(b"ab\x03\r"), Some(Key::Stop));
    assert_eq!(key_in(b"ab\r\x03"), Some(Key::Wake));
}

#[test]
fn the_key_mode_reads_each_key_unechoed_and_without_signals() {
    let (device, _controller) = crate::execution::tests::terminal::pair();
    let mut settings = rustix::termios::tcgetattr(&device).unwrap();
    settings.local_modes = LocalModes::ICANON
        | LocalModes::ECHO
        | LocalModes::ISIG
        | LocalModes::IEXTEN
        | LocalModes::ECHOE;
    settings.input_modes = InputModes::IXON | InputModes::ICRNL;
    let keys = key_mode(settings);
    assert_eq!(keys.local_modes, LocalModes::ECHOE);
    // Enter still reaches the screen as a newline.
    assert_eq!(keys.input_modes, InputModes::ICRNL);
    assert_eq!(keys.special_codes[SpecialCodeIndex::VMIN], 1);
    assert_eq!(keys.special_codes[SpecialCodeIndex::VTIME], 0);
}
