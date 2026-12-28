//! A real UI Automation client, in another thread of this process, against a hidden window.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use dolf_uiprobe::{AccessChange, AccessClient, AccessElement};
use dolf_window::{
    AccessAction, AccessFocus, AccessId, AccessNode, AccessRect, AccessRequest, AccessRole,
    AccessValue, App, Control, Window, WindowEvent, run,
};
use windows::Win32::UI::WindowsAndMessaging::{InSendMessage, OBJID_CLIENT, WM_APP, WM_GETOBJECT};

use super::support::{SENTINEL, TIMEOUT, hidden_window, post, post_marker, record, send};

const WAIT: Duration = Duration::from_secs(5);

const TABS: u64 = 1;
const FIRST: u64 = 2;
const SECOND: u64 = 3;
const BUTTON: u64 = 4;
const FIELD: u64 = 5;

/// Two tabs, a button and a field; the button adds a text.
#[derive(Default)]
struct Described {
    second: bool,
    text: String,
    pressed: bool,
    started: u32,
    /// How many of those times the client was still waiting for its answer.
    in_time: u32,
    requests: Vec<AccessRequest>,
    timed_out: bool,
}

impl Described {
    fn nodes(&self) -> Vec<AccessNode> {
        let node = |id, parent: Option<u64>, role, tag, y: f32| AccessNode {
            parent: parent.map(AccessId),
            rect: AccessRect {
                x: 10.0,
                y,
                w: 100.0,
                h: 20.0,
            },
            ..AccessNode::new(AccessId(id), role, tag, tag)
        };
        let tab = |id, tag, y, on| AccessNode {
            selected: Some(on),
            ..node(id, Some(TABS), AccessRole::Tab, tag, y)
        };
        let mut nodes = vec![
            AccessNode {
                rect: AccessRect {
                    x: 0.0,
                    y: 0.0,
                    w: 200.0,
                    h: 60.0,
                },
                ..node(TABS, None, AccessRole::TabList, "tabs", 0.0)
            },
            tab(FIRST, "first", 10.0, !self.second),
            tab(SECOND, "second", 30.0, self.second),
            AccessNode {
                press: true,
                ..node(BUTTON, None, AccessRole::Button, "button", 70.0)
            },
            AccessNode {
                focus: if self.pressed {
                    AccessFocus::Has
                } else {
                    AccessFocus::Can
                },
                value: Some(AccessValue {
                    text: self.text.clone(),
                    editable: true,
                }),
                ..node(FIELD, None, AccessRole::Edit, "field", 100.0)
            },
        ];
        if self.pressed {
            nodes.push(node(6, None, AccessRole::Text, "note", 130.0));
        }
        nodes
    }
}

impl App for Described {
    fn event(&mut self, window: &Window, event: WindowEvent) -> Control {
        match event {
            WindowEvent::AccessStarted => {
                self.started += 1;
                // SAFETY: plain query with no arguments.
                self.in_time += u32::from(unsafe { InSendMessage() }.as_bool());
            }
            WindowEvent::Access(request) => {
                match (request.id.0, &request.action) {
                    (FIRST | SECOND, AccessAction::Select) => {
                        self.second = request.id.0 == SECOND;
                    }
                    (BUTTON, AccessAction::Press) => self.pressed = true,
                    (FIELD, AccessAction::SetValue(text)) => self.text.clone_from(text),
                    _ => {}
                }
                self.requests.push(request);
            }
            WindowEvent::Marker(SENTINEL) => return Control::Exit,
            WindowEvent::Marker(TIMEOUT) => {
                self.timed_out = true;
                return Control::Exit;
            }
            _ => return Control::Idle,
        }
        window.publish_access(self.nodes());
        Control::Idle
    }

    fn frame(&mut self, _window: &Window) -> Control {
        Control::Idle
    }

    fn frame_waitable(&self) -> Option<isize> {
        None
    }
}

fn find<'a>(tree: &'a [AccessElement], tag: &str) -> &'a AccessElement {
    tree.iter()
        .find(|e| e.tag == tag)
        .unwrap_or_else(|| panic!("no {tag} in {tree:#?}"))
}

/// Runs the window while `client` works in another thread, and closes it once it ends.
fn with_client(client: impl FnOnce(&AccessClient) + Send + 'static) -> Described {
    let window = hidden_window();
    let hwnd = window.hwnd();
    assert!(!window.access_active());
    let worker = thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            client(&AccessClient::connect(hwnd, std::process::id()).unwrap());
        }));
        post_marker(hwnd, SENTINEL);
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    });
    let mut app = Described::default();
    run(&window, &mut app).unwrap();
    drop(window);
    worker.join().unwrap();
    app
}

#[test]
fn a_client_sees_the_whole_tree_from_its_first_look() {
    let app = with_client(|client| {
        let tree = client.tree().unwrap();
        let tags: Vec<_> = tree.iter().map(|e| (e.depth, e.tag.as_str())).collect();
        assert_eq!(
            tags[1..],
            [
                (1, "tabs"),
                (2, "first"),
                (2, "second"),
                (1, "button"),
                (1, "field")
            ],
            "the frame of the window is not there twice: {tree:#?}"
        );
        assert_eq!(tree[0].name, "dolf-window test");
        assert!(find(&tree, "first").is("selected"));
        assert_eq!(find(&tree, "second").position, Some((2, 2)));
        assert!(find(&tree, "button").is("press"));
        let (field, button) = (find(&tree, "field"), find(&tree, "button"));
        assert_eq!(field.value.as_deref(), Some(""));
        // The gap between both, in DIPs, at the scale of the window.
        assert!(field.rect[1] - button.rect[1] >= 30);
        assert_eq!(field.rect[0], button.rect[0]);
    });
    assert_eq!(app.started, 1);
    assert_eq!(app.in_time, 1, "the answer was an empty window");
    assert_eq!(app.requests, [], "looking asks for nothing");
}

#[test]
fn a_client_acts_on_the_window_and_hears_what_changes() {
    let app = with_client(|client| {
        let tree = client.tree().unwrap();
        let listener = client.listen().unwrap();
        let hears = |change: AccessChange| {
            let (seen, found) = listener.wait_for(&change, WAIT);
            assert!(found, "no {change:?} in {seen:?}");
        };
        client.select(find(&tree, "second")).unwrap();
        hears(AccessChange::Selected("second".into()));
        client.set_value(find(&tree, "field"), "typed").unwrap();
        hears(AccessChange::Value("field".into()));
        client.press(find(&tree, "button")).unwrap();
        hears(AccessChange::Pressed("button".into()));
        let after = client.tree().unwrap();
        assert!(after.iter().any(|e| e.tag == "note"), "{after:#?}");
        assert!(find(&after, "second").is("selected"));
        assert_eq!(find(&after, "field").value.as_deref(), Some("typed"));
        assert!(find(&after, "field").is("focused"));
    });
    let asked = |id, action| AccessRequest {
        id: AccessId(id),
        action,
    };
    assert_eq!(
        app.requests,
        [
            asked(SECOND, AccessAction::Select),
            asked(FIELD, AccessAction::SetValue("typed".into())),
            asked(BUTTON, AccessAction::Press),
        ]
    );
}

/// The window goes away while a client holds its elements and listens: neither waits for the
/// other, and the client is told that they are gone.
#[test]
fn a_window_closes_with_a_client_attached() {
    let window = hidden_window();
    let hwnd = window.hwnd();
    let (closed, wait_closed) = mpsc::channel::<()>();
    let worker = thread::spawn(move || {
        let client = AccessClient::connect(hwnd, std::process::id()).unwrap();
        let tree = client.tree().unwrap();
        let listener = client.listen().unwrap();
        post_marker(hwnd, SENTINEL);
        wait_closed.recv_timeout(WAIT).expect("the window closes");
        assert!(client.press(find(&tree, "button")).is_err());
        assert!(client.name_now(find(&tree, "field")).is_err());
        drop(listener);
    });
    run(&window, &mut Described::default()).unwrap();
    drop(window);
    closed.send(()).unwrap();
    worker.join().unwrap();
}

#[test]
fn other_objects_and_spoofed_messages_start_nothing() {
    let events = record(|window| {
        // MSAA clients ask for these; Windows answers them.
        for object in [OBJID_CLIENT.0, 0, 1, -24] {
            send(window.hwnd(), WM_GETOBJECT, 0, object as isize);
        }
        post(window.hwnd(), WM_APP + 1, 7, 7);
        assert!(!window.access_active());
        // Nobody asked: publishing does nothing.
        window.publish_access(Described::default().nodes());
        assert!(!window.access_active());
    });
    assert_eq!(events, []);
}

/// The object id is the low half of `lParam`: some callers do not extend its sign.
#[test]
fn a_client_is_recognised_in_both_widths() {
    for lparam in [-25_isize, 0xFFFF_FFE7] {
        let events = record(|window| {
            assert_ne!(send(window.hwnd(), WM_GETOBJECT, 0, lparam), 0);
            assert!(window.access_active());
            send(window.hwnd(), WM_GETOBJECT, 0, lparam);
        });
        assert_eq!(events, [WindowEvent::AccessStarted]);
    }
}

/// The message carries nothing: what is delivered is what the providers queued.
#[test]
fn a_message_without_requests_delivers_nothing() {
    let events = record(|window| {
        let hwnd = window.hwnd();
        send(hwnd, WM_GETOBJECT, 0, -25);
        post(hwnd, WM_APP + 1, 0, 0);
    });
    assert_eq!(events, [WindowEvent::AccessStarted]);
}
