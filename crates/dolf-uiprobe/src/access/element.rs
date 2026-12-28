//! The elements of a window, read in one call.

use std::fmt;

use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Accessibility::{
    ExpandCollapseState_Expanded, IUIAutomation, IUIAutomationElement, TreeScope_Subtree,
    UIA_AutomationIdPropertyId, UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_HasKeyboardFocusPropertyId,
    UIA_HelpTextPropertyId, UIA_IsEnabledPropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId, UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_IsOffscreenPropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId, UIA_IsValuePatternAvailablePropertyId,
    UIA_LocalizedControlTypePropertyId, UIA_NamePropertyId, UIA_PROPERTY_ID,
    UIA_PositionInSetPropertyId, UIA_SelectionItemIsSelectedPropertyId, UIA_SizeOfSetPropertyId,
    UIA_ValueValuePropertyId,
};
use windows::core::{BSTR, Result};

/// Everything that is read of an element.
const PROPERTIES: [UIA_PROPERTY_ID; 19] = [
    UIA_ControlTypePropertyId,
    UIA_LocalizedControlTypePropertyId,
    UIA_AutomationIdPropertyId,
    UIA_NamePropertyId,
    UIA_HelpTextPropertyId,
    UIA_IsEnabledPropertyId,
    UIA_IsKeyboardFocusablePropertyId,
    UIA_HasKeyboardFocusPropertyId,
    UIA_IsOffscreenPropertyId,
    UIA_BoundingRectanglePropertyId,
    UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_ValueValuePropertyId,
    UIA_PositionInSetPropertyId,
    UIA_SizeOfSetPropertyId,
];

/// An element as the client saw it when it read the tree.
#[derive(Clone)]
pub struct AccessElement {
    /// How deep it is: 0 for the window.
    pub depth: usize,
    /// The index of the element that holds it, in the list it came in.
    pub parent: Option<usize>,
    /// Its kind in words, as a screen reader says it (in the language of the system).
    pub kind: String,
    /// The number of its control type (`UIA_*ControlTypeId`).
    pub control_type: i32,
    /// Its `AutomationId`.
    pub tag: String,
    pub name: String,
    pub help: String,
    /// The text of a field.
    pub value: Option<String>,
    /// Among the choices it belongs to: its place, from 1, and how many there are.
    pub position: Option<(i32, i32)>,
    /// Left, top, right and bottom, in screen pixels.
    pub rect: [i32; 4],
    states: Vec<&'static str>,
    pub(super) element: IUIAutomationElement,
}

impl AccessElement {
    /// Whether it is `state`: `disabled`, `focusable`, `focused`, `offscreen`, `press` (it can
    /// be), `selected`, `unselected`, `expanded` or `collapsed`.
    #[must_use]
    pub fn is(&self, state: &str) -> bool {
        self.states.contains(&state)
    }
}

/// One line of a dump of the tree: indented, with everything but the place.
impl fmt::Debug for AccessElement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:indent$}{}", "", self.kind, indent = self.depth * 2)?;
        write!(f, " {:?} #{}", self.name, self.tag)?;
        if let Some(value) = &self.value {
            write!(f, " value={value:?}")?;
        }
        if let Some((at, of)) = self.position {
            write!(f, " {at}/{of}")?;
        }
        if !self.states.is_empty() {
            write!(f, " [{}]", self.states.join(" "))?;
        }
        if !self.help.is_empty() {
            write!(f, " ({})", self.help)?;
        }
        Ok(())
    }
}

/// Reads `root` and everything under it.
pub(super) fn read(
    automation: &IUIAutomation,
    root: &IUIAutomationElement,
) -> Result<Vec<AccessElement>> {
    // SAFETY: live objects; the request holds plain numbers.
    let cached = unsafe {
        let request = automation.CreateCacheRequest()?;
        request.SetTreeScope(TreeScope_Subtree)?;
        for property in PROPERTIES {
            request.AddProperty(property)?;
        }
        root.BuildUpdatedCache(&request)?
    };
    let mut out = Vec::new();
    walk(&cached, None, 0, &mut out)?;
    Ok(out)
}

fn walk(
    element: &IUIAutomationElement,
    parent: Option<usize>,
    depth: usize,
    out: &mut Vec<AccessElement>,
) -> Result<()> {
    let me = out.len();
    out.push(describe(element, parent, depth)?);
    // SAFETY: a live element whose children were cached; a null list means that it has none.
    let children = match unsafe { element.GetCachedChildren() } {
        Ok(children) => children,
        Err(err) if err.code().is_ok() => return Ok(()),
        Err(err) => return Err(err),
    };
    // SAFETY: indexes below the length of a live array.
    unsafe {
        for i in 0..children.Length()? {
            walk(&children.GetElement(i)?, Some(me), depth + 1, out)?;
        }
    }
    Ok(())
}

fn flag(of: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> bool {
    // SAFETY: a live element with the property in its cache.
    let value = unsafe { of.GetCachedPropertyValue(property) };
    value.is_ok_and(|v| bool::try_from(&v).unwrap_or(false))
}

fn number(of: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> i32 {
    // SAFETY: as in `flag`.
    let value = unsafe { of.GetCachedPropertyValue(property) };
    value.map_or(0, |v| i32::try_from(&v).unwrap_or(0))
}

fn text(of: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> String {
    // SAFETY: as in `flag`.
    let value = unsafe { of.GetCachedPropertyValue(property) };
    value.map_or_else(
        |_| String::new(),
        |v| BSTR::try_from(&v).map_or_else(|_| String::new(), |b| b.to_string()),
    )
}

fn describe(
    element: &IUIAutomationElement,
    parent: Option<usize>,
    depth: usize,
) -> Result<AccessElement> {
    // SAFETY: a live element with its place in the cache.
    let rect = unsafe { element.CachedBoundingRectangle() }?;
    let has = |property| flag(element, property);
    let choice = has(UIA_IsSelectionItemPatternAvailablePropertyId);
    let opens = has(UIA_IsExpandCollapsePatternAvailablePropertyId);
    let open = number(element, UIA_ExpandCollapseExpandCollapseStatePropertyId)
        == ExpandCollapseState_Expanded.0;
    let chosen = has(UIA_SelectionItemIsSelectedPropertyId);
    let states = [
        ("disabled", !has(UIA_IsEnabledPropertyId)),
        ("focusable", has(UIA_IsKeyboardFocusablePropertyId)),
        ("focused", has(UIA_HasKeyboardFocusPropertyId)),
        ("offscreen", has(UIA_IsOffscreenPropertyId)),
        ("press", has(UIA_IsInvokePatternAvailablePropertyId)),
        ("selected", choice && chosen),
        ("unselected", choice && !chosen),
        ("expanded", opens && open),
        ("collapsed", opens && !open),
    ];
    let place = (
        number(element, UIA_PositionInSetPropertyId),
        number(element, UIA_SizeOfSetPropertyId),
    );
    Ok(AccessElement {
        depth,
        parent,
        kind: text(element, UIA_LocalizedControlTypePropertyId),
        control_type: number(element, UIA_ControlTypePropertyId),
        tag: text(element, UIA_AutomationIdPropertyId),
        name: text(element, UIA_NamePropertyId),
        help: text(element, UIA_HelpTextPropertyId),
        value: has(UIA_IsValuePatternAvailablePropertyId)
            .then(|| text(element, UIA_ValueValuePropertyId)),
        position: (place.1 > 0).then_some(place),
        rect: [rect.left, rect.top, rect.right, rect.bottom],
        states: states.iter().filter(|s| s.1).map(|s| s.0).collect(),
        element: element.clone(),
    })
}

/// The tag of the element at `(x, y)`, if it belongs to the process `pid`.
pub(super) fn tag_at(automation: &IUIAutomation, (x, y): (i32, i32), pid: u32) -> Option<String> {
    // SAFETY: a live object and plain numbers; the tag is read only after checking whose the
    // element is.
    unsafe {
        let element = automation.ElementFromPoint(POINT { x, y }).ok()?;
        let owner = element.CurrentProcessId().ok()?;
        (owner.cast_unsigned() == pid).then(|| element.CurrentAutomationId())?
    }
    .ok()
    .map(|tag| tag.to_string())
}
