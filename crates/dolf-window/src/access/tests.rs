//! The providers called directly, as UI Automation calls them, on a hidden window.

use std::sync::Arc;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{
    IExpandCollapseProvider, IInvokeProvider, IRawElementProviderFragment,
    IRawElementProviderFragmentRoot, IRawElementProviderSimple, IValueProvider,
    NavigateDirection_FirstChild, NavigateDirection_LastChild, NavigateDirection_NextSibling,
    NavigateDirection_Parent, UIA_E_ELEMENTNOTENABLED, UIA_InvokePatternId, UIA_SelectionPatternId,
    UIA_ValuePatternId,
};
use windows::core::{HRESULT, HSTRING, Interface};

use super::element::{Element, INVALID_OPERATION};
use super::provider::Root;
use super::shared::{NOT_AVAILABLE, Shared};
use super::{
    AccessAction, AccessFocus, AccessId, AccessNode, AccessRect, AccessRequest, AccessRole,
    AccessValue,
};
use crate::{Show, Window, WindowOptions};

fn window() -> Window {
    Window::create(&WindowOptions {
        title: "dolf-window access test".into(),
        client_dip: (400, 300),
        show: Show::Hidden,
        custom_frame: false,
        icon_resource: None,
        test_commands: false,
    })
    .expect("create window")
}

fn node(id: u64, parent: Option<u64>, role: AccessRole) -> AccessNode {
    AccessNode {
        parent: parent.map(AccessId),
        rect: AccessRect {
            x: 10.0,
            y: 10.0,
            w: 50.0,
            h: 20.0,
        },
        ..AccessNode::new(AccessId(id), role, "node", "name")
    }
}

const GROUP: u64 = 1;
const BUTTON: u64 = 2;
const FIELD: u64 = 3;

fn nodes() -> Vec<AccessNode> {
    let button = AccessNode {
        press: true,
        ..node(BUTTON, Some(GROUP), AccessRole::Button)
    };
    let field = AccessNode {
        focus: AccessFocus::Has,
        value: Some(AccessValue {
            text: "hello".into(),
            editable: true,
        }),
        ..node(FIELD, Some(GROUP), AccessRole::Edit)
    };
    vec![node(GROUP, None, AccessRole::Group), button, field]
}

fn shared(window: &Window) -> Arc<Shared> {
    let shared = Arc::new(Shared::new(HWND(window.hwnd() as *mut _)));
    shared.publish(nodes(), 1.0);
    shared
}

fn element(shared: &Arc<Shared>, id: u64) -> IRawElementProviderFragment {
    Element::new(shared, AccessId(id)).into()
}

/// The tag of nothing: a call that answered `NULL`.
fn is_null<T>(result: windows::core::Result<T>) -> bool {
    result.is_err_and(|e| e.code().is_ok())
}

fn same(a: &IRawElementProviderFragment, b: &IRawElementProviderFragment) -> bool {
    use windows::Win32::System::Ole::{SafeArrayDestroy, SafeArrayGetElement};
    let id = |of: &IRawElementProviderFragment| {
        // SAFETY: an array of three `VT_I4`, read by index and freed once.
        unsafe {
            let array = of.GetRuntimeId().unwrap();
            let parts = [0, 1, 2].map(|i| {
                let mut part = 0_i32;
                SafeArrayGetElement(array, &raw const i, (&raw mut part).cast()).unwrap();
                part
            });
            SafeArrayDestroy(array).unwrap();
            parts
        }
    };
    id(a) == id(b)
}

#[test]
fn the_tree_is_walked_from_the_window_and_back() {
    let window = window();
    let shared = shared(&window);
    let root: IRawElementProviderFragment = Root::new(&shared).into();
    // SAFETY: live providers.
    unsafe {
        let group = root.Navigate(NavigateDirection_FirstChild).unwrap();
        assert!(same(&group, &element(&shared, GROUP)));
        assert!(is_null(root.Navigate(NavigateDirection_Parent)));
        let button = group.Navigate(NavigateDirection_FirstChild).unwrap();
        let field = group.Navigate(NavigateDirection_LastChild).unwrap();
        assert!(same(&button, &element(&shared, BUTTON)));
        assert!(same(&field, &element(&shared, FIELD)));
        let next = button.Navigate(NavigateDirection_NextSibling).unwrap();
        assert!(same(&next, &field));
        assert!(is_null(field.Navigate(NavigateDirection_NextSibling)));
        let up = field.Navigate(NavigateDirection_Parent).unwrap();
        assert!(same(&up, &group));
        // Out of the group is the window, whose own provider goes on.
        let top = group.Navigate(NavigateDirection_Parent).unwrap();
        assert!(top.cast::<IRawElementProviderFragmentRoot>().is_ok());
        let focused = root
            .cast::<IRawElementProviderFragmentRoot>()
            .unwrap()
            .GetFocus()
            .unwrap();
        assert!(same(&focused, &field));
    }
}

#[test]
fn a_node_has_only_the_patterns_it_can_do() {
    let window = window();
    let shared = shared(&window);
    let simple = |id| -> IRawElementProviderSimple { element(&shared, id).cast().unwrap() };
    // SAFETY: live providers.
    unsafe {
        let button = simple(BUTTON);
        assert!(button.GetPatternProvider(UIA_InvokePatternId).is_ok());
        assert!(is_null(button.GetPatternProvider(UIA_ValuePatternId)));
        assert!(is_null(
            simple(GROUP).GetPatternProvider(UIA_SelectionPatternId)
        ));
        let value = simple(FIELD)
            .GetPatternProvider(UIA_ValuePatternId)
            .unwrap();
        let value: IValueProvider = value.cast().unwrap();
        assert_eq!(value.Value().unwrap().to_string(), "hello");
        assert!(!value.IsReadOnly().unwrap().as_bool());
    }
}

#[test]
fn what_a_client_asks_waits_for_the_window() {
    let window = window();
    let shared = shared(&window);
    // SAFETY: live providers and a string that outlives the calls.
    unsafe {
        element(&shared, BUTTON)
            .cast::<IInvokeProvider>()
            .unwrap()
            .Invoke()
            .unwrap();
        let field = element(&shared, FIELD);
        field.SetFocus().unwrap();
        let value: IValueProvider = field.cast().unwrap();
        value.SetValue(&HSTRING::from("typed")).unwrap();
        // What cannot be done is refused at once.
        let refused = element(&shared, BUTTON).SetFocus().unwrap_err();
        assert_eq!(refused.code(), INVALID_OPERATION);
        let read_only: IValueProvider = element(&shared, BUTTON).cast().unwrap();
        let refused = read_only.SetValue(&HSTRING::from("x")).unwrap_err();
        assert_eq!(refused.code(), INVALID_OPERATION);
    }
    let asked = |id, action| AccessRequest {
        id: AccessId(id),
        action,
    };
    assert_eq!(
        shared.take_requests(),
        [
            asked(BUTTON, AccessAction::Press),
            asked(FIELD, AccessAction::Focus),
            asked(FIELD, AccessAction::SetValue("typed".into())),
        ]
    );
    assert_eq!(shared.take_requests(), []);
}

#[test]
fn a_disabled_node_is_refused_and_a_flood_too() {
    let window = window();
    let shared = shared(&window);
    let button: IInvokeProvider = element(&shared, BUTTON).cast().unwrap();
    // SAFETY: live providers.
    unsafe {
        let accepted = (0..200).filter(|_| button.Invoke().is_ok()).count();
        assert_eq!(accepted, 64);
        assert_eq!(shared.take_requests().len(), 64);
        let mut disabled = nodes();
        disabled[1].enabled = false;
        shared.publish(disabled, 1.0);
        let refused = button.Invoke().unwrap_err();
        assert_eq!(
            refused.code(),
            HRESULT(UIA_E_ELEMENTNOTENABLED.cast_signed())
        );
    }
    assert_eq!(shared.take_requests(), []);
}

#[test]
fn a_node_that_is_gone_and_a_closed_window_are_not_available() {
    let window = window();
    let shared = shared(&window);
    let gone = |result: windows::core::Result<()>| {
        assert_eq!(result.unwrap_err().code(), NOT_AVAILABLE);
    };
    let button = element(&shared, BUTTON);
    let group = element(&shared, GROUP);
    let root: IRawElementProviderFragment = Root::new(&shared).into();
    // SAFETY: live providers.
    unsafe {
        shared.publish(vec![node(GROUP, None, AccessRole::Group)], 1.0);
        gone(button.cast::<IInvokeProvider>().unwrap().Invoke());
        gone(button.BoundingRectangle().map(|_| ()));
        gone(button.Navigate(NavigateDirection_Parent).map(|_| ()));
        assert!(group.BoundingRectangle().is_ok());
        shared.close();
        gone(group.BoundingRectangle().map(|_| ()));
        gone(group.FragmentRoot().map(|_| ()));
        gone(group.cast::<IExpandCollapseProvider>().unwrap().Expand());
        gone(root.Navigate(NavigateDirection_FirstChild).map(|_| ()));
        gone(root.SetFocus());
    }
}

#[test]
fn the_same_interface_is_not_published_twice() {
    let window = window();
    let shared = shared(&window);
    assert!(shared.publish(nodes(), 1.0).is_none());
    assert!(shared.publish(nodes(), 1.5).is_some(), "another DPI");
    assert!(shared.publish(Vec::new(), 1.5).is_some());
}
