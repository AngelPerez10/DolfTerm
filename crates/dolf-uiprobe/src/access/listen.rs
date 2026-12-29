//! What a window tells its clients, collected for a test.

// What `#[implement]` expands to.
#![allow(clippy::ref_as_ptr, clippy::inline_always)]

use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomation5, IUIAutomationCacheRequest, IUIAutomationElement,
    IUIAutomationEventHandler, IUIAutomationEventHandler_Impl,
    IUIAutomationFocusChangedEventHandler, IUIAutomationFocusChangedEventHandler_Impl,
    IUIAutomationNotificationEventHandler, IUIAutomationNotificationEventHandler_Impl,
    IUIAutomationPropertyChangedEventHandler, IUIAutomationPropertyChangedEventHandler_Impl,
    IUIAutomationStructureChangedEventHandler, IUIAutomationStructureChangedEventHandler_Impl,
    NotificationKind, NotificationProcessing, StructureChangeType, TreeScope_Subtree,
    UIA_AutomationIdPropertyId, UIA_EVENT_ID, UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_Invoke_InvokedEventId, UIA_IsEnabledPropertyId, UIA_NamePropertyId, UIA_PROPERTY_ID,
    UIA_ProcessIdPropertyId, UIA_SelectionItem_ElementSelectedEventId, UIA_Text_TextChangedEventId,
    UIA_Text_TextSelectionChangedEventId, UIA_ValueValuePropertyId,
};
use windows::core::{BSTR, Interface, Ref, Result, implement};

/// Something that changed, and the tag of the element it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessChange {
    /// It has the keyboard focus now.
    Focus(String),
    /// Its children are others.
    Children(String),
    Name(String),
    Value(String),
    Enabled(String),
    Expanded(String),
    /// It is the selected one now.
    Selected(String),
    Pressed(String),
    /// It shows another text.
    Text(String),
    /// Its cursor is in another place, or its selection is another.
    Cursor(String),
    /// What a screen reader is asked to say aloud.
    Said(String),
}

/// Runs in the threads of UI Automation.
#[implement(
    IUIAutomationFocusChangedEventHandler,
    IUIAutomationStructureChangedEventHandler,
    IUIAutomationPropertyChangedEventHandler,
    IUIAutomationEventHandler,
    IUIAutomationNotificationEventHandler
)]
struct Handler {
    changes: Sender<AccessChange>,
    owner_pid: u32,
}

impl Handler {
    /// Passes on the change of `sender`, unless it is of another process: the focus is watched
    /// in the whole desktop, and what other programs do is nobody's business here.
    fn tell(&self, sender: &Ref<'_, IUIAutomationElement>, what: fn(String) -> AccessChange) {
        let Some(sender) = sender.as_ref() else {
            return;
        };
        // SAFETY: a live element with both properties in its cache.
        unsafe {
            if sender.CachedProcessId().ok() == Some(self.owner_pid.cast_signed())
                && let Ok(tag) = sender.CachedAutomationId()
            {
                let _ = self.changes.send(what(tag.to_string()));
            }
        }
    }
}

impl IUIAutomationFocusChangedEventHandler_Impl for Handler_Impl {
    fn HandleFocusChangedEvent(&self, sender: Ref<'_, IUIAutomationElement>) -> Result<()> {
        self.tell(&sender, AccessChange::Focus);
        Ok(())
    }
}

impl IUIAutomationStructureChangedEventHandler_Impl for Handler_Impl {
    fn HandleStructureChangedEvent(
        &self,
        sender: Ref<'_, IUIAutomationElement>,
        _change: StructureChangeType,
        _runtime_id: *const SAFEARRAY,
    ) -> Result<()> {
        self.tell(&sender, AccessChange::Children);
        Ok(())
    }
}

/// The properties that are watched.
const WATCHED: [UIA_PROPERTY_ID; 4] = [
    UIA_NamePropertyId,
    UIA_ValueValuePropertyId,
    UIA_IsEnabledPropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
];

impl IUIAutomationPropertyChangedEventHandler_Impl for Handler_Impl {
    #[allow(non_upper_case_globals)] // the names of the API
    fn HandlePropertyChangedEvent(
        &self,
        sender: Ref<'_, IUIAutomationElement>,
        property: UIA_PROPERTY_ID,
        _now: &VARIANT,
    ) -> Result<()> {
        let what = match property {
            UIA_NamePropertyId => AccessChange::Name,
            UIA_ValueValuePropertyId => AccessChange::Value,
            UIA_IsEnabledPropertyId => AccessChange::Enabled,
            _ => AccessChange::Expanded,
        };
        self.tell(&sender, what);
        Ok(())
    }
}

impl IUIAutomationEventHandler_Impl for Handler_Impl {
    fn HandleAutomationEvent(
        &self,
        sender: Ref<'_, IUIAutomationElement>,
        event: UIA_EVENT_ID,
    ) -> Result<()> {
        #[allow(non_upper_case_globals)] // the names of the API
        let what = match event {
            UIA_Invoke_InvokedEventId => AccessChange::Pressed,
            UIA_Text_TextChangedEventId => AccessChange::Text,
            UIA_Text_TextSelectionChangedEventId => AccessChange::Cursor,
            _ => AccessChange::Selected,
        };
        self.tell(&sender, what);
        Ok(())
    }
}

impl IUIAutomationNotificationEventHandler_Impl for Handler_Impl {
    fn HandleNotificationEvent(
        &self,
        sender: Ref<'_, IUIAutomationElement>,
        _kind: NotificationKind,
        _processing: NotificationProcessing,
        said: &BSTR,
        _activity: &BSTR,
    ) -> Result<()> {
        // SAFETY: a live element with the property in its cache.
        let owner = sender
            .as_ref()
            .and_then(|s| unsafe { s.CachedProcessId() }.ok());
        if owner == Some(self.owner_pid.cast_signed()) {
            let _ = self.changes.send(AccessChange::Said(said.to_string()));
        }
        Ok(())
    }
}

const EVENTS: [UIA_EVENT_ID; 4] = [
    UIA_SelectionItem_ElementSelectedEventId,
    UIA_Invoke_InvokedEventId,
    UIA_Text_TextChangedEventId,
    UIA_Text_TextSelectionChangedEventId,
];

/// Collects what changes in a window until it is dropped.
#[derive(Debug)]
pub struct AccessListener {
    automation: IUIAutomation,
    root: IUIAutomationElement,
    focus: IUIAutomationFocusChangedEventHandler,
    structure: IUIAutomationStructureChangedEventHandler,
    property: IUIAutomationPropertyChangedEventHandler,
    event: IUIAutomationEventHandler,
    said: IUIAutomationNotificationEventHandler,
    changes: Receiver<AccessChange>,
}

impl AccessListener {
    pub(super) fn new(
        automation: &IUIAutomation,
        root: &IUIAutomationElement,
        owner_pid: u32,
    ) -> Result<AccessListener> {
        let (sender, changes) = mpsc::channel();
        let handler = || Handler {
            changes: sender.clone(),
            owner_pid,
        };
        let me = AccessListener {
            automation: automation.clone(),
            root: root.clone(),
            focus: handler().into(),
            structure: handler().into(),
            property: handler().into(),
            event: handler().into(),
            said: handler().into(),
            changes,
        };
        me.start()?;
        Ok(me)
    }

    fn start(&self) -> Result<()> {
        let (automation, root) = (&self.automation, &self.root);
        // SAFETY: live objects, added and removed on the same thread (this type is not `Send`).
        unsafe {
            let cache: IUIAutomationCacheRequest = automation.CreateCacheRequest()?;
            cache.AddProperty(UIA_AutomationIdPropertyId)?;
            cache.AddProperty(UIA_ProcessIdPropertyId)?;
            automation.AddFocusChangedEventHandler(&cache, &self.focus)?;
            automation.AddStructureChangedEventHandler(
                root,
                TreeScope_Subtree,
                &cache,
                &self.structure,
            )?;
            automation.AddPropertyChangedEventHandlerNativeArray(
                root,
                TreeScope_Subtree,
                &cache,
                &self.property,
                &WATCHED,
            )?;
            automation
                .cast::<IUIAutomation5>()?
                .AddNotificationEventHandler(root, TreeScope_Subtree, &cache, &self.said)?;
            for event in EVENTS {
                automation.AddAutomationEventHandler(
                    event,
                    root,
                    TreeScope_Subtree,
                    &cache,
                    &self.event,
                )?;
            }
        }
        Ok(())
    }

    /// Waits until `change` arrives, at most `timeout`: everything that arrived until then, and
    /// whether it did.
    #[must_use]
    pub fn wait_for(&self, change: &AccessChange, timeout: Duration) -> (Vec<AccessChange>, bool) {
        let deadline = Instant::now() + timeout;
        let mut seen = Vec::new();
        while let Ok(next) = self
            .changes
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            let found = next == *change;
            seen.push(next);
            if found {
                return (seen, true);
            }
        }
        (seen, false)
    }
}

impl Drop for AccessListener {
    fn drop(&mut self) {
        // SAFETY: the handlers that `start` added, on the same thread; removing one that was not
        // added only fails.
        unsafe {
            let _ = self.automation.RemoveFocusChangedEventHandler(&self.focus);
            let _ = self
                .automation
                .cast::<IUIAutomation5>()
                .and_then(|a| a.RemoveNotificationEventHandler(&self.root, &self.said));
            let _ = self
                .automation
                .RemoveStructureChangedEventHandler(&self.root, &self.structure);
            let _ = self
                .automation
                .RemovePropertyChangedEventHandler(&self.root, &self.property);
            for event in EVENTS {
                let _ =
                    self.automation
                        .RemoveAutomationEventHandler(event, &self.root, &self.event);
            }
        }
    }
}
