//! Telling the clients that listen what changed. Always from the thread of [`super::teller`] and
//! with no lock held: UI Automation calls the providers back while it raises an event, and waits
//! for the clients.

use std::sync::Arc;
use std::time::Instant;

use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    ExpandCollapseState_Collapsed, ExpandCollapseState_Expanded, IRawElementProviderSimple,
    NotificationKind_ActionCompleted, NotificationProcessing_All,
    NotificationProcessing_CurrentThenMostRecent, StructureChangeType_ChildrenInvalidated,
    UIA_AutomationFocusChangedEventId, UIA_EVENT_ID,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_Invoke_InvokedEventId,
    UIA_IsEnabledPropertyId, UIA_NamePropertyId, UIA_PROPERTY_ID,
    UIA_SelectionItem_ElementSelectedEventId, UIA_Text_TextChangedEventId,
    UIA_Text_TextSelectionChangedEventId, UIA_ValueValuePropertyId, UiaClientsAreListening,
    UiaRaiseAutomationEvent, UiaRaiseAutomationPropertyChangedEvent, UiaRaiseNotificationEvent,
    UiaRaiseStructureChangedEvent,
};
use windows::core::{BSTR, Result};

use super::diff::{Change, changes};
use super::element::Element;
use super::provider::Root;
use super::shared::{Shared, Snapshot};
use super::spoken::{Speaker, Spoken};
use super::teller::News;
use super::tree::AccessId;

fn listening() -> bool {
    // SAFETY: plain query with no arguments.
    unsafe { UiaClientsAreListening() }.as_bool()
}

/// What the clients know.
#[derive(Debug)]
pub(super) struct Told {
    pub(super) now: Arc<Snapshot>,
    pub(super) speaker: Speaker,
}

/// Tells `news` to whoever listens, and what is to be said by now; returns when to come back for
/// the rest. A client that went away only makes the call fail, and the next one asks again:
/// nothing to do about either.
pub(super) fn tell(shared: &Arc<Shared>, told: &mut Told, news: News) -> Option<Instant> {
    let listening = listening();
    if listening {
        for id in news.pressed {
            let _ = event(shared, id, UIA_Invoke_InvokedEventId);
        }
    }
    if let Some(now) = news.now {
        let old = std::mem::replace(&mut told.now, now);
        if listening {
            for change in changes(&old.tree, &told.now.tree) {
                let _ = raise(shared, change);
            }
            // The old one too: the client may be listening only since then.
            for tree in [&old.tree, &told.now.tree] {
                told.speaker.see(tree, Instant::now());
            }
        }
    }
    if !listening {
        // Whoever comes later reads the pane, and is told what changes from then on.
        told.speaker = Speaker::default();
        return None;
    }
    if let Some(spoken) = told.speaker.speak(Instant::now()) {
        let _ = say(shared, &spoken);
    }
    told.speaker.due()
}

/// Has a screen reader say what the output added.
fn say(shared: &Arc<Shared>, spoken: &Spoken) -> Result<()> {
    let order = if spoken.only_latest {
        NotificationProcessing_CurrentThenMostRecent
    } else {
        NotificationProcessing_All
    };
    // SAFETY: a live provider, and two strings that outlive the call, which copies them.
    unsafe {
        UiaRaiseNotificationEvent(
            &provider(shared, spoken.id),
            NotificationKind_ActionCompleted,
            order,
            &BSTR::from(spoken.text.as_str()),
            &BSTR::from("terminal-output"),
        )
    }
}

fn provider(shared: &Arc<Shared>, id: AccessId) -> IRawElementProviderSimple {
    Element::new(shared, id).into()
}

fn raise(shared: &Arc<Shared>, change: Change) -> Result<()> {
    match change {
        Change::Children(of) => {
            let of = of.map_or_else(|| Root::new(shared).into(), |id| provider(shared, id));
            // SAFETY: a live provider; this kind of change takes no runtime id.
            unsafe {
                UiaRaiseStructureChangedEvent(
                    &of,
                    StructureChangeType_ChildrenInvalidated,
                    std::ptr::null_mut(),
                    0,
                )
            }
        }
        Change::Name { id, old, new } => {
            let (old, new) = (old.as_str().into(), new.as_str().into());
            property(shared, id, UIA_NamePropertyId, &old, &new)
        }
        Change::Value { id, old, new } => {
            let (old, new) = (old.as_str().into(), new.as_str().into());
            property(shared, id, UIA_ValueValuePropertyId, &old, &new)
        }
        Change::Enabled { id, now } => {
            let (old, new) = ((!now).into(), now.into());
            property(shared, id, UIA_IsEnabledPropertyId, &old, &new)
        }
        Change::Expanded { id, now } => {
            let state = |open: bool| -> VARIANT {
                if open {
                    ExpandCollapseState_Expanded.0.into()
                } else {
                    ExpandCollapseState_Collapsed.0.into()
                }
            };
            let property_id = UIA_ExpandCollapseExpandCollapseStatePropertyId;
            property(shared, id, property_id, &state(!now), &state(now))
        }
        Change::Selected(id) => event(shared, id, UIA_SelectionItem_ElementSelectedEventId),
        Change::Text(id) => event(shared, id, UIA_Text_TextChangedEventId),
        Change::Cursor(id) => event(shared, id, UIA_Text_TextSelectionChangedEventId),
        Change::Focus(id) => event(shared, id, UIA_AutomationFocusChangedEventId),
    }
}

fn event(shared: &Arc<Shared>, id: AccessId, what: UIA_EVENT_ID) -> Result<()> {
    // SAFETY: a live provider and an event it can raise.
    unsafe { UiaRaiseAutomationEvent(&provider(shared, id), what) }
}

fn property(
    shared: &Arc<Shared>,
    id: AccessId,
    what: UIA_PROPERTY_ID,
    old: &VARIANT,
    new: &VARIANT,
) -> Result<()> {
    // SAFETY: a live provider, and two values that outlive the call, which copies them.
    unsafe { UiaRaiseAutomationPropertyChangedEvent(&provider(shared, id), what, old, new) }
}
