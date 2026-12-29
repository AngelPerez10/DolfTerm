use super::*;

#[test]
fn startup_text_even_after_silence_or_a_reset_does_not_finish_a_task() {
    let t = Instant::now();
    let mut a = AgentTrack::default();
    submit(&mut a); // the shell command that opens the agent
    a.on_agent(CLAUDE, t);
    a.on_progress(Progress::Clear, t);
    for n in [1, 7, 21] {
        a.on_output(t + s(n));
        assert_eq!(a.activity(), Activity::Idle);
        assert!(a.on_deadline(t + s(n) + CALM));
        assert_eq!(a.activity(), Activity::Idle);
        assert_eq!(a.deadline(), None);
    }
    submit(&mut a);
    a.on_output(t + s(31));
    assert_eq!(a.activity(), Activity::Working);
    a.on_deadline(t + s(34));
    assert_eq!(a.activity(), Activity::Done);
    a.on_activate(t + s(35));
    a.on_output(t + s(37));
    assert_eq!(a.activity(), Activity::Waiting);
}

#[test]
fn typing_editing_or_cancelling_are_not_submissions() {
    use dolf_term::Key;
    let t = Instant::now();
    let mut a = AgentTrack::default();
    a.on_agent(CLAUDE, t);
    for key in [
        Key::Char(' '),
        Key::Enter,
        Key::Char('x'),
        Key::Backspace,
        Key::Enter,
        Key::Char('y'),
        Key::Escape,
        Key::Enter,
        Key::Char('z'),
    ] {
        send(&mut a, key);
        a.on_output(t);
        assert_eq!(a.activity(), Activity::Idle);
    }
    send(&mut a, Key::Enter);
    a.on_output(t);
    assert_eq!(a.activity(), Activity::Working);
}

#[test]
fn win32_paste_and_enter_but_not_shift_enter_or_key_up() {
    use dolf_term::{SHIFT_PRESSED, Win32Key};
    let t = Instant::now();
    let mut a = AgentTrack::default();
    a.on_agent(CLAUDE, t);
    let enter = Win32Key {
        down: true,
        vk: 13,
        scan: 28,
        unicode: 13,
        repeat: 1,
        control: 0,
    };
    a.pasted(5);
    a.sent_records(&[
        Win32Key {
            control: SHIFT_PRESSED,
            ..enter
        },
        Win32Key {
            down: false,
            ..enter
        },
    ]);
    a.on_output(t);
    assert_eq!(a.activity(), Activity::Idle);
    a.sent_records(&[enter]);
    a.on_output(t);
    assert_eq!(a.activity(), Activity::Working);
}

#[test]
fn initial_prompt_belongs_only_to_the_launched_agent() {
    let t = Instant::now();
    let mut a = AgentTrack::default();
    a.launched_prompt("claude");
    a.on_agent(None, t);
    a.on_agent(CLAUDE, t);
    a.on_output(t + s(1));
    assert_eq!(a.activity(), Activity::Working);
    a.on_agent(None, t + s(2));
    a.on_agent(CLAUDE, t + s(3));
    a.on_output(t + s(4));
    assert_eq!(a.activity(), Activity::Idle);
    let mut b = AgentTrack::default();
    b.launched_prompt("claude");
    b.on_agent(Some(1), t);
    b.on_output(t + s(1));
    assert_eq!(b.activity(), Activity::Idle);
}

/// A permission is accepted, and the last prompt repeated from the history, without typing.
#[test]
fn after_its_first_task_an_enter_alone_goes_on() {
    use dolf_term::Key;
    let t = Instant::now();
    let mut a = AgentTrack::default();
    a.on_agent(CLAUDE, t);
    submit(&mut a);
    a.on_output(t + s(1));
    a.on_deadline(t + s(4));
    assert_eq!(a.activity(), Activity::Done);
    a.on_user_input(t + s(10), InputKind::Key);
    send(&mut a, Key::Enter);
    // What it draws at once is the answer to the key.
    a.on_output(t + s(10));
    assert_eq!(a.activity(), Activity::Waiting);
    a.on_output(t + s(11));
    assert_eq!(a.activity(), Activity::Working);
    // Another agent in the same pane starts again.
    a.on_agent(None, t + s(12));
    a.on_agent(CLAUDE, t + s(13));
    send(&mut a, Key::Enter);
    a.on_output(t + s(14));
    assert_eq!(a.activity(), Activity::Idle);
}
