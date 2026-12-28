#![allow(clippy::unnecessary_cast)]
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};

use objc2::rc::{Retained, WeakId};
use objc2::runtime::{AnyObject, Sel};
use objc2::{declare_class, msg_send, msg_send_id, mutability, sel, ClassType, DeclaredClass};
use objc2_app_kit::{
    NSApplication, NSCursor, NSEvent, NSEventPhase, NSResponder, NSTextInputClient,
    NSTrackingArea, NSTrackingAreaOptions, NSView, NSViewFrameDidChangeNotification, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSAttributedString, NSAttributedStringKey, NSCopying,
    NSMutableAttributedString, NSNotFound, NSNotificationCenter, NSObject, NSObjectProtocol,
    NSPoint, NSRange, NSRect, NSSize, NSString, NSUInteger,
};

use objc2_quartz_core::CADisplayLink;
mod display_link;
pub(crate) use display_link::{flush_document_scroll, stop_document_scroll, take_document_scroll};

use super::app_state::ApplicationDelegate;
use super::cursor::{default_cursor, invisible_cursor};
use super::event::{
    code_to_key, code_to_location, create_key_event, event_mods, lalt_pressed, ralt_pressed,
    scancode_to_physicalkey, KeyEventExtra,
};
use super::window::WinitWindow;
use super::DEVICE_ID;
use crate::dpi::{LogicalPosition, LogicalSize, PhysicalPosition};
use crate::event::{
    DeviceEvent, ElementState, Ime, KeyEvent, Modifiers, MouseButton, MouseScrollDelta, TouchPhase,
    WindowEvent,
};
use crate::keyboard::{Key, KeyCode, KeyLocation, ModifiersState, NamedKey};
use crate::platform::macos::OptionAsAlt;

#[derive(Debug)]
struct CursorState {
    visible: bool,
    cursor: Retained<NSCursor>,
}

fn is_hand(icon: &NSCursor) -> bool {
    icon == &*NSCursor::openHandCursor() || icon == &*NSCursor::closedHandCursor()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HandOwner {
    id: super::WindowId,
    background: bool,
}

// The permission is per process. Keep it only while a background hand
// owns the pointer. Revoking it immediately after set can drop a stationary
// hand back to an arrow even though NSCursor.currentCursor still says hand.
fn set_hand_owner(next: Option<HandOwner>) -> bool {
    let was_background = CURSOR_OWNER.get().is_some_and(|owner| owner.background);
    let background = next.is_some_and(|owner| owner.background);
    if background != was_background && !super::ffi::allow_background_cursor(background) {
        return false;
    }
    CURSOR_OWNER.set(next);
    true
}

fn release_owned_hand(id: super::WindowId, current: &NSCursor, restore: impl FnOnce(bool)) {
    let Some(owner) = CURSOR_OWNER.get().filter(|owner| owner.id == id) else { return };
    if owner.background || is_hand(current) {
        restore(owner.background);
    }
    set_hand_owner(None);
}

impl Default for CursorState {
    fn default() -> Self {
        Self { visible: true, cursor: default_cursor() }
    }
}

#[derive(Debug, Eq, PartialEq, Clone, Copy, Default)]
enum ImeState {
    #[default]
    /// The IME events are disabled, so only `ReceivedCharacter` is being sent to the user.
    Disabled,

    /// The ground state of enabled IME input. It means that both Preedit and regular keyboard
    /// input could be start from it.
    Ground,

    /// The IME is in preedit.
    Preedit,

    /// The text was just committed, so the next input from the keyboard must be ignored.
    Committed,
}

bitflags::bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct ModLocationMask: u8 {
        const LEFT     = 0b0001;
        const RIGHT    = 0b0010;
    }
}
impl ModLocationMask {
    fn from_location(loc: KeyLocation) -> ModLocationMask {
        match loc {
            KeyLocation::Left => ModLocationMask::LEFT,
            KeyLocation::Right => ModLocationMask::RIGHT,
            _ => unreachable!(),
        }
    }
}

fn key_to_modifier(key: &Key) -> Option<ModifiersState> {
    match key {
        Key::Named(NamedKey::Alt) => Some(ModifiersState::ALT),
        Key::Named(NamedKey::Control) => Some(ModifiersState::CONTROL),
        Key::Named(NamedKey::Super) => Some(ModifiersState::SUPER),
        Key::Named(NamedKey::Shift) => Some(ModifiersState::SHIFT),
        _ => None,
    }
}

fn get_right_modifier_code(key: &Key) -> KeyCode {
    match key {
        Key::Named(NamedKey::Alt) => KeyCode::AltRight,
        Key::Named(NamedKey::Control) => KeyCode::ControlRight,
        Key::Named(NamedKey::Shift) => KeyCode::ShiftRight,
        Key::Named(NamedKey::Super) => KeyCode::SuperRight,
        _ => unreachable!(),
    }
}

fn get_left_modifier_code(key: &Key) -> KeyCode {
    match key {
        Key::Named(NamedKey::Alt) => KeyCode::AltLeft,
        Key::Named(NamedKey::Control) => KeyCode::ControlLeft,
        Key::Named(NamedKey::Shift) => KeyCode::ShiftLeft,
        Key::Named(NamedKey::Super) => KeyCode::SuperLeft,
        _ => unreachable!(),
    }
}

#[derive(Debug)]
pub struct ViewState {
    /// Strong reference to the global application state.
    app_delegate: Retained<ApplicationDelegate>,

    force_click: Cell<crate::platform::force_click::Gesture>,
    scroll_zoom_gate: Cell<crate::platform::pinch::ScrollZoomGate>,
    wheel: Cell<crate::platform::macos::pacing::WheelAcceleration>,
    pacing_enabled: Cell<bool>,
    link: RefCell<Option<Retained<CADisplayLink>>>,
    expiry: RefCell<Option<Retained<objc2_foundation::NSTimer>>>,
    captured: RefCell<Option<crate::event::MacScrollSample>>,
    pending: RefCell<crate::platform::macos::pacing::ScrollQueue>,
    cursor_state: RefCell<CursorState>,
    ime_position: Cell<NSPoint>,
    ime_size: Cell<NSSize>,
    modifiers: Cell<Modifiers>,
    phys_modifiers: RefCell<HashMap<Key, ModLocationMask>>,
    tracking_areas: RefCell<Vec<Retained<NSTrackingArea>>>,
    hover_timer: RefCell<Option<Retained<objc2_foundation::NSTimer>>>,
    pointer_inside: Cell<bool>,
    ime_state: Cell<ImeState>,
    input_source: RefCell<String>,

    /// True iff the application wants IME events.
    ///
    /// Can be set using `set_ime_allowed`
    ime_allowed: Cell<bool>,

    /// While AppKit interprets a key press. Text it inserts then arrives with
    /// the key itself; at any other time nothing else would deliver it.
    in_key_down: Cell<bool>,

    /// True if the current key event should be forwarded
    /// to the application, even during IME
    forward_key_to_app: Cell<bool>,

    marked_text: RefCell<Retained<NSMutableAttributedString>>,
    accepts_first_mouse: bool,

    // Weak reference because the window keeps a strong reference to the view
    _ns_window: WeakId<WinitWindow>,
    window_id: super::WindowId,

    /// The state of the `Option` as `Alt`.
    option_as_alt: Cell<OptionAsAlt>,

    /// Cached `(draggable, quantized_rects)` so steady frames never mutate AppKit's view tree.
    no_drag_signature: RefCell<Option<(bool, Vec<[i32; 4]>)>>,
    /// Transparent `NSView` punch-outs that keep interactive controls and below-bar space
    /// non-draggable while letting WindowServer move the window from empty bar space.
    no_drag_views: RefCell<Vec<Retained<WinitNoDragView>>>,
    /// Punch-outs waiting for the mouse button to come up. A click that
    /// changes the top bar (a tab switch) must not remove the view its press
    /// went to before its release: AppKit sends the release to that view,
    /// and a removed view has no superview to hand it on to.
    no_drag_held: RefCell<Option<(bool, Vec<[i32; 4]>)>>,
    /// Punch-outs taken out of the view at the last rebuild, kept alive until
    /// the next so none is freed while an event it handed on is under way.
    no_drag_retired: RefCell<Vec<Retained<WinitNoDragView>>>,
}

thread_local! {
    // A late exit from the previous window must not change the new one's cursor.
    static CURSOR_OWNER: Cell<Option<HandOwner>> = const { Cell::new(None) };
    static PENDING_DRAG_PLAN: RefCell<Option<crate::platform::macos::TitleBarDragPlan>> =
        const { RefCell::new(None) };
    static LAST_LEFT_PRESS: Cell<Option<(isize, u64, isize)>> = const { Cell::new(None) };
    static LEFT_PRESS_SEQ: Cell<u64> = const { Cell::new(0) };
    static FIRST_MOUSE: Cell<Option<isize>> = const { Cell::new(None) };
}

pub(crate) fn set_title_bar_drag_plan(plan: crate::platform::macos::TitleBarDragPlan) {
    PENDING_DRAG_PLAN.with(|slot| *slot.borrow_mut() = Some(plan));
}

pub(crate) fn take_title_bar_drag_plan() -> Option<crate::platform::macos::TitleBarDragPlan> {
    PENDING_DRAG_PLAN.with(|slot| slot.borrow_mut().take())
}

pub(crate) fn last_left_press() -> Option<(isize, u64, isize)> {
    LAST_LEFT_PRESS.with(Cell::get)
}

declare_class!(
    #[derive(Debug)]
    pub(super) struct WinitNoDragView;

    unsafe impl ClassType for WinitNoDragView {
        #[inherits(NSResponder, NSObject)]
        type Super = NSView;
        type Mutability = mutability::MainThreadOnly;
        const NAME: &'static str = "WinitNoDragView";
    }

    impl DeclaredClass for WinitNoDragView {}

    unsafe impl WinitNoDragView {
        #[method(mouseDownCanMoveWindow)]
        fn mouse_down_can_move_window(&self) -> bool {
            false
        }

        #[method(acceptsFirstResponder)]
        fn accepts_first_responder(&self) -> bool {
            // AppKit requires a view in the titlebar band to return YES from
            // `acceptsFirstResponder` (with `mouseDownCanMoveWindow == NO`) to
            // exclude its rect from WindowServer's native drag region.
            true
        }

        #[method(becomeFirstResponder)]
        fn become_first_responder(&self) -> bool {
            if let Some(superview) = unsafe { self.superview() } {
                if let Some(window) = self.window() {
                    let _ = window.makeFirstResponder(Some(&superview));
                }
            }
            false
        }

        #[method(acceptsFirstMouse:)]
        fn accepts_first_mouse(&self, event: Option<&NSEvent>) -> bool {
            if let Some(superview) = unsafe { self.superview() } {
                unsafe { msg_send![&*superview, acceptsFirstMouse: event] }
            } else {
                false
            }
        }

        #[method(mouseMoved:)]
        fn mouse_moved(&self, event: &NSEvent) {
            if let Some(superview) = unsafe { self.superview() } {
                let _: () = unsafe { msg_send![&*superview, mouseMoved: event] };
            }
        }

        #[method(mouseDown:)]
        fn mouse_down(&self, event: &NSEvent) {
            if let Some(superview) = unsafe { self.superview() } {
                let _: () = unsafe { msg_send![&*superview, mouseDown: event] };
            }
        }

        #[method(mouseDragged:)]
        fn mouse_dragged(&self, event: &NSEvent) {
            if let Some(superview) = unsafe { self.superview() } {
                let _: () = unsafe { msg_send![&*superview, mouseDragged: event] };
            }
        }

        #[method(mouseUp:)]
        fn mouse_up(&self, event: &NSEvent) {
            if let Some(superview) = unsafe { self.superview() } {
                let _: () = unsafe { msg_send![&*superview, mouseUp: event] };
            }
        }

        #[method(rightMouseDown:)]
        fn right_mouse_down(&self, event: &NSEvent) {
            if let Some(superview) = unsafe { self.superview() } {
                let _: () = unsafe { msg_send![&*superview, rightMouseDown: event] };
            }
        }

        #[method(rightMouseDragged:)]
        fn right_mouse_dragged(&self, event: &NSEvent) {
            if let Some(superview) = unsafe { self.superview() } {
                let _: () = unsafe { msg_send![&*superview, rightMouseDragged: event] };
            }
        }

        #[method(rightMouseUp:)]
        fn right_mouse_up(&self, event: &NSEvent) {
            if let Some(superview) = unsafe { self.superview() } {
                let _: () = unsafe { msg_send![&*superview, rightMouseUp: event] };
            }
        }

        #[method(otherMouseDown:)]
        fn other_mouse_down(&self, event: &NSEvent) {
            if let Some(superview) = unsafe { self.superview() } {
                let _: () = unsafe { msg_send![&*superview, otherMouseDown: event] };
            }
        }

        #[method(otherMouseDragged:)]
        fn other_mouse_dragged(&self, event: &NSEvent) {
            if let Some(superview) = unsafe { self.superview() } {
                let _: () = unsafe { msg_send![&*superview, otherMouseDragged: event] };
            }
        }

        #[method(otherMouseUp:)]
        fn other_mouse_up(&self, event: &NSEvent) {
            if let Some(superview) = unsafe { self.superview() } {
                let _: () = unsafe { msg_send![&*superview, otherMouseUp: event] };
            }
        }
    }
);

impl WinitNoDragView {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        unsafe { msg_send_id![super(mtm.alloc().set_ivars(())), initWithFrame: frame] }
    }
}

declare_class!(
    pub(super) struct WinitView;

    unsafe impl ClassType for WinitView {
        #[inherits(NSResponder, NSObject)]
        type Super = NSView;
        type Mutability = mutability::MainThreadOnly;
        const NAME: &'static str = "WinitView";
    }

    impl DeclaredClass for WinitView {
        type Ivars = ViewState;
    }

    unsafe impl WinitView {
        #[method(prevScrollExpiry:)]
        fn scroll_expiry(&self, timer: &objc2_foundation::NSTimer) {
            self.check_expiry(timer);
        }

        #[method(prevDisplayTick:)]
        fn display_tick(&self, link: &CADisplayLink) {
            self.on_display_tick(link);
        }

        #[method(isFlipped)]
        fn is_flipped(&self) -> bool {
            // `winit` uses the upper-left corner as the origin.
            true
        }

        #[method(mouseDownCanMoveWindow)]
        fn mouse_down_can_move_window(&self) -> bool {
            self.ivars()._ns_window.load().is_some_and(|window| {
                !window.styleMask().contains(NSWindowStyleMask::FullScreen)
                    && unsafe { window.isMovable() }
            })
        }

        #[method(updateTrackingAreas)]
        fn update_tracking_areas(&self) {
            let _: () = unsafe { objc2::msg_send![super(self), updateTrackingAreas] };
            for area in self.ivars().tracking_areas.take() {
                unsafe { self.removeTrackingArea(&area) };
            }
            // AppKit doesn't support CursorUpdate with ActiveAlways. Keep
            // background hover separate from key-window cursor ownership.
            let mtm = MainThreadMarker::from(self);
            let areas = tracking_options().map(|options| unsafe {
                let area = NSTrackingArea::initWithRect_options_owner_userInfo(
                    mtm.alloc(), self.bounds(), options | NSTrackingAreaOptions::NSTrackingInVisibleRect,
                    Some(self), None,
                );
                self.addTrackingArea(&area);
                area
            });
            self.ivars().tracking_areas.replace(areas.into());
        }

        #[method(frameDidChange:)]
        fn frame_did_change(&self, _event: &NSEvent) {
            trace_scope!("frameDidChange:");
            let rect = self.frame();
            // Emit resize event here rather than from windowDidResize because:
            // 1. When a new window is created as a tab, the frame size may change without a window resize occurring.
            // 2. Even when a window resize does occur on a new tabbed window, it contains the wrong size (includes tab height).
            let logical_size = LogicalSize::new(rect.size.width as f64, rect.size.height as f64);
            let size = logical_size.to_physical::<u32>(self.scale_factor());
            self.queue_event(WindowEvent::Resized(size));
        }

        #[method(drawRect:)]
        fn draw_rect(&self, _rect: NSRect) {
            trace_scope!("drawRect:");

            // It's a workaround for https://github.com/rust-windowing/winit/issues/2640, don't replace with `self.window_id()`.
            if let Some(window) = self.ivars()._ns_window.load() {
                self.ivars().app_delegate.handle_redraw(window.id());
            }

            // This is a direct subclass of NSView, no need to call superclass' drawRect:
        }

        #[method(acceptsFirstResponder)]
        fn accepts_first_responder(&self) -> bool {
            trace_scope!("acceptsFirstResponder");
            true
        }

        // This is necessary to prevent a beefy terminal error on MacBook Pros:
        // IMKInputSession [0x7fc573576ff0 presentFunctionRowItemTextInputViewWithEndpoint:completionHandler:] : [self textInputContext]=0x7fc573558e10 *NO* NSRemoteViewController to client, NSError=Error Domain=NSCocoaErrorDomain Code=4099 "The connection from pid 0 was invalidated from this process." UserInfo={NSDebugDescription=The connection from pid 0 was invalidated from this process.}, com.apple.inputmethod.EmojiFunctionRowItem
        // TODO: Add an API extension for using `NSTouchBar`
        #[method_id(touchBar)]
        fn touch_bar(&self) -> Option<Retained<NSObject>> {
            trace_scope!("touchBar");
            None
        }

        #[method(cursorUpdate:)]
        fn cursor_update(&self, _: &NSEvent) {
            self.apply_cursor_now();
        }
    }

    unsafe impl NSTextInputClient for WinitView {
        #[method(hasMarkedText)]
        fn has_marked_text(&self) -> bool {
            trace_scope!("hasMarkedText");
            self.ivars().marked_text.borrow().length() > 0
        }

        #[method(markedRange)]
        fn marked_range(&self) -> NSRange {
            trace_scope!("markedRange");
            let length = self.ivars().marked_text.borrow().length();
            if length > 0 {
                NSRange::new(0, length)
            } else {
                // Documented to return `{NSNotFound, 0}` if there is no marked range.
                NSRange::new(NSNotFound as NSUInteger, 0)
            }
        }

        #[method(selectedRange)]
        fn selected_range(&self) -> NSRange {
            trace_scope!("selectedRange");
            // Documented to return `{NSNotFound, 0}` if there is no selection.
            NSRange::new(NSNotFound as NSUInteger, 0)
        }

        #[method(setMarkedText:selectedRange:replacementRange:)]
        fn set_marked_text(
            &self,
            string: &NSObject,
            selected_range: NSRange,
            _replacement_range: NSRange,
        ) {
            // TODO: Use _replacement_range, requires changing the event to report surrounding text.
            trace_scope!("setMarkedText:selectedRange:replacementRange:");

            // SAFETY: This method is guaranteed to get either a `NSString` or a `NSAttributedString`.
            let (marked_text, string) = if string.is_kind_of::<NSAttributedString>() {
                let string: *const NSObject = string;
                let string: *const NSAttributedString = string.cast();
                let string = unsafe { &*string };
                (
                    NSMutableAttributedString::from_attributed_nsstring(string),
                    string.string(),
                )
            } else {
                let string: *const NSObject = string;
                let string: *const NSString = string.cast();
                let string = unsafe { &*string };
                (
                    NSMutableAttributedString::from_nsstring(string),
                    string.copy(),
                )
            };

            // Update marked text.
            *self.ivars().marked_text.borrow_mut() = marked_text;

            // Notify IME is active if application still doesn't know it.
            if self.ivars().ime_state.get() == ImeState::Disabled {
                *self.ivars().input_source.borrow_mut() = self.current_input_source();
                self.queue_event(WindowEvent::Ime(Ime::Enabled));
            }

            if unsafe { self.hasMarkedText() } {
                self.ivars().ime_state.set(ImeState::Preedit);
            } else {
                // In case the preedit was cleared, set IME into the Ground state.
                self.ivars().ime_state.set(ImeState::Ground);
            }

            let cursor_range = if string.is_empty() {
                // An empty string basically means that there's no preedit, so indicate that by
                // sending a `None` cursor range.
                None
            } else {
                // Clamp to string length to avoid NSRangeException from out-of-bounds
                // indices sent by macOS IME (e.g. native Pinyin, see
                // https://github.com/alacritty/alacritty/issues/8791).
                let len = string.length();
                let location = selected_range.location.min(len);
                let end = selected_range.end().min(len);
                // Convert the selected range from UTF-16 indices to UTF-8 indices.
                let sub_string_a = unsafe { string.substringToIndex(location) };
                let sub_string_b = unsafe { string.substringToIndex(end) };
                let lowerbound_utf8 = sub_string_a.len();
                let upperbound_utf8 = sub_string_b.len();
                Some((lowerbound_utf8, upperbound_utf8))
            };

            // Send WindowEvent for updating marked text
            self.queue_event(WindowEvent::Ime(Ime::Preedit(string.to_string(), cursor_range)));
        }

        #[method(unmarkText)]
        fn unmark_text(&self) {
            trace_scope!("unmarkText");
            *self.ivars().marked_text.borrow_mut() = NSMutableAttributedString::new();

            let input_context = self.inputContext().expect("input context");
            input_context.discardMarkedText();

            self.queue_event(WindowEvent::Ime(Ime::Preedit(String::new(), None)));
            if self.is_ime_enabled() {
                // Leave the Preedit self.ivars()
                self.ivars().ime_state.set(ImeState::Ground);
            } else {
                tracing::warn!("Expected to have IME enabled when receiving unmarkText");
            }
        }

        #[method_id(validAttributesForMarkedText)]
        fn valid_attributes_for_marked_text(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            trace_scope!("validAttributesForMarkedText");
            NSArray::new()
        }

        #[method_id(attributedSubstringForProposedRange:actualRange:)]
        fn attributed_substring_for_proposed_range(
            &self,
            _range: NSRange,
            _actual_range: *mut NSRange,
        ) -> Option<Retained<NSAttributedString>> {
            trace_scope!("attributedSubstringForProposedRange:actualRange:");
            None
        }

        #[method(characterIndexForPoint:)]
        fn character_index_for_point(&self, _point: NSPoint) -> NSUInteger {
            trace_scope!("characterIndexForPoint:");
            0
        }

        #[method(firstRectForCharacterRange:actualRange:)]
        fn first_rect_for_character_range(
            &self,
            _range: NSRange,
            _actual_range: *mut NSRange,
        ) -> NSRect {
            trace_scope!("firstRectForCharacterRange:actualRange:");
            let rect = NSRect::new(
                self.ivars().ime_position.get(),
                self.ivars().ime_size.get()
            );
            // Return value is expected to be in screen coordinates, so we need a conversion here
            self.window()
                .convertRectToScreen(self.convertRect_toView(rect, None))
        }

        #[method(insertText:replacementRange:)]
        fn insert_text(&self, string: &NSObject, replacement_range: NSRange) {
            trace_scope!("insertText:replacementRange:");

            // SAFETY: This method is guaranteed to get either a `NSString` or a `NSAttributedString`.
            let string = if string.is_kind_of::<NSAttributedString>() {
                let string: *const NSObject = string;
                let string: *const NSAttributedString = string.cast();
                unsafe { &*string }.string().to_string()
            } else {
                let string: *const NSObject = string;
                let string: *const NSString = string.cast();
                unsafe { &*string }.to_string()
            };

            let is_control = string.chars().next().is_some_and(|c| c.is_control());

            if unsafe { self.hasMarkedText() } && self.is_ime_enabled() && !is_control {
                self.queue_event(WindowEvent::Ime(Ime::Preedit(String::new(), None)));
                self.queue_event(WindowEvent::Ime(Ime::Commit(string)));
                if self.ivars().in_key_down.get() {
                    self.ivars().ime_state.set(ImeState::Committed);
                } else {
                    // No key press is left to end the composition, as with
                    // dictation; the next one must type.
                    *self.ivars().marked_text.borrow_mut() = NSMutableAttributedString::new();
                    self.ivars().ime_state.set(ImeState::Ground);
                }
            } else if self.ivars().ime_allowed.get() && !is_control && !string.is_empty() {
                let in_key_down = self.ivars().in_key_down.get();
                // An accent picked while holding a letter replaces that letter.
                let accent = replacement_range.location != NSNotFound as NSUInteger
                    && replacement_range.length == 1;
                if accent {
                    self.queue_backspace();
                    if in_key_down {
                        self.ivars().ime_state.set(ImeState::Committed);
                    }
                }
                // The emoji panel, dictation or a service inserts with no key.
                if accent || !in_key_down {
                    self.queue_event(WindowEvent::Ime(Ime::Commit(string)));
                }
            }
        }

        // Basically, we're sent this message whenever a keyboard event that doesn't generate a "human
        // readable" character happens, i.e. newlines, tabs, and Ctrl+C.
        #[method(doCommandBySelector:)]
        fn do_command_by_selector(&self, _command: Sel) {
            trace_scope!("doCommandBySelector:");
            // We shouldn't forward any character from just committed text, since we'll end up sending
            // it twice with some IMEs like Korean one. We'll also always send `Enter` in that case,
            // which is not desired given it was used to confirm IME input.
            if self.ivars().ime_state.get() == ImeState::Committed {
                return;
            }

            self.ivars().forward_key_to_app.set(true);

            if unsafe { self.hasMarkedText() } && self.ivars().ime_state.get() == ImeState::Preedit
            {
                // Leave preedit so that we also report the key-up for this key.
                self.ivars().ime_state.set(ImeState::Ground);
            }
        }
    }

    unsafe impl WinitView {
        #[method(keyDown:)]
        fn key_down(&self, event: &NSEvent) {
            trace_scope!("keyDown:");
            {
                let mut prev_input_source = self.ivars().input_source.borrow_mut();
                let current_input_source = self.current_input_source();
                if *prev_input_source != current_input_source && self.is_ime_enabled() {
                    *prev_input_source = current_input_source;
                    drop(prev_input_source);
                    self.ivars().ime_state.set(ImeState::Disabled);
                    self.queue_event(WindowEvent::Ime(Ime::Disabled));
                }
            }

            // Get the characters from the event.
            let old_ime_state = self.ivars().ime_state.get();
            self.ivars().forward_key_to_app.set(false);
            let event = replace_event(event, self.option_as_alt());

            // The `interpretKeyEvents` function might call
            // `setMarkedText`, `insertText`, and `doCommandBySelector`.
            // It's important that we call this before queuing the KeyboardInput, because
            // we must send the `KeyboardInput` event during IME if it triggered
            // `doCommandBySelector`. (doCommandBySelector means that the keyboard input
            // is not handled by IME and should be handled by the application)
            if self.ivars().ime_allowed.get() {
                let events_for_nsview = NSArray::from_slice(&[&*event]);
                let interpreting = KeyDown::start(&self.ivars().in_key_down);
                unsafe { self.interpretKeyEvents(&events_for_nsview) };
                drop(interpreting);

                // If the text was committed we must treat the next keyboard event as IME related.
                if self.ivars().ime_state.get() == ImeState::Committed {
                    // Remove any marked text, so normal input can continue.
                    *self.ivars().marked_text.borrow_mut() = NSMutableAttributedString::new();
                }
            }

            self.update_modifiers(&event, false);

            let had_ime_input = match self.ivars().ime_state.get() {
                ImeState::Committed => {
                    // Allow normal input after the commit.
                    self.ivars().ime_state.set(ImeState::Ground);
                    true
                }
                ImeState::Preedit => true,
                // `key_down` could result in preedit clear, so compare old and current state.
                _ => old_ime_state != self.ivars().ime_state.get(),
            };

            if !had_ime_input || self.ivars().forward_key_to_app.get() {
                let key_event = create_key_event(&event, true, unsafe { event.isARepeat() });
                self.queue_event(WindowEvent::KeyboardInput {
                    device_id: DEVICE_ID,
                    event: key_event,
                    is_synthetic: false,
                });
            }
        }

        #[method(keyUp:)]
        fn key_up(&self, event: &NSEvent) {
            trace_scope!("keyUp:");

            let event = replace_event(event, self.option_as_alt());
            self.update_modifiers(&event, false);

            // We want to send keyboard input when we are currently in the ground state.
            if matches!(
                self.ivars().ime_state.get(),
                ImeState::Ground | ImeState::Disabled
            ) {
                self.queue_event(WindowEvent::KeyboardInput {
                    device_id: DEVICE_ID,
                    event: create_key_event(&event, false, false),
                    is_synthetic: false,
                });
            }
        }

        #[method(coveHoverFlags:)]
        fn hover_flags(&self, _: &objc2_foundation::NSTimer) {
            let Some(window) = self.ivars()._ns_window.load() else {
                return self.stop_hover();
            };
            let background = !self.app_active();
            if (window.isKeyWindow() && !background) || self.pointer_in_view().is_none() {
                return self.stop_hover();
            }
            let flags = super::event::modifiers_from_flags(unsafe { NSEvent::modifierFlags_class() });
            if self.replace_modifiers(flags) != flags {
                self.queue_event(WindowEvent::ModifiersChanged(flags));
            } else if CURSOR_OWNER.get().is_some_and(|owner| {
                owner.id == window.id() && owner.background != background
            }) {
                // Another window became key or the app deactivated while
                // this one was already non-key. Its focus didn't change.
                self.apply_cursor_now();
            }
        }

        #[method(flagsChanged:)]
        fn flags_changed(&self, event: &NSEvent) {
            trace_scope!("flagsChanged:");

            // A newly exposed window may not have received a mouse move yet.
            if !self.ivars().pointer_inside.get() {
                if let Some(point) = self.pointer_in_view() {
                    self.enter_if_needed();
                    self.queue_event(WindowEvent::CursorMoved {
                        device_id: DEVICE_ID,
                        position: LogicalPosition::new(point.x, point.y).to_physical(self.scale_factor()),
                    });
                }
            }
            self.update_modifiers(event, true);
        }

        // prev: the menu bar's Cut, Copy, Paste and Select All take their
        // keys before the view sees them; these hand the keys on, so the
        // application handles them as it does without a menu.
        #[method(cut:)]
        fn cut(&self, _sender: Option<&AnyObject>) {
            self.edit_key("x", 7);
        }

        #[method(copy:)]
        fn copy(&self, _sender: Option<&AnyObject>) {
            self.edit_key("c", 8);
        }

        #[method(paste:)]
        fn paste(&self, _sender: Option<&AnyObject>) {
            self.edit_key("v", 9);
        }

        #[method(selectAll:)]
        fn select_all(&self, _sender: Option<&AnyObject>) {
            self.edit_key("a", 0);
        }

        #[method(insertTab:)]
        fn insert_tab(&self, _sender: Option<&AnyObject>) {
            trace_scope!("insertTab:");
            let window = self.window();
            if let Some(first_responder) = window.firstResponder() {
                if *first_responder == ***self {
                    window.selectNextKeyView(Some(self))
                }
            }
        }

        #[method(insertBackTab:)]
        fn insert_back_tab(&self, _sender: Option<&AnyObject>) {
            trace_scope!("insertBackTab:");
            let window = self.window();
            if let Some(first_responder) = window.firstResponder() {
                if *first_responder == ***self {
                    window.selectPreviousKeyView(Some(self))
                }
            }
        }

        // Allows us to receive Cmd-. (the shortcut for closing a dialog)
        // https://bugs.eclipse.org/bugs/show_bug.cgi?id=300620#c6
        #[method(cancelOperation:)]
        fn cancel_operation(&self, _sender: Option<&AnyObject>) {
            let mtm = MainThreadMarker::from(self);
            trace_scope!("cancelOperation:");

            let event = NSApplication::sharedApplication(mtm)
                .currentEvent()
                .expect("could not find current event");

            self.update_modifiers(&event, false);
            let event = create_key_event(&event, true, unsafe { event.isARepeat() });

            self.queue_event(WindowEvent::KeyboardInput {
                device_id: DEVICE_ID,
                event,
                is_synthetic: false,
            });
        }

        // In the past (?), `mouseMoved:` events were not generated when the
        // user hovered over a window from a separate window, and as such the
        // application might not know the location of the mouse in the event.
        //
        // To fix this, we emit `mouse_motion` inside of mouse click, mouse
        // scroll, magnify and other gesture event handlers, to ensure that
        // the application's state of where the mouse click was located is up
        // to date.
        //
        // See https://github.com/rust-windowing/winit/pull/1490 for history.

        #[method(mouseDown:)]
        fn mouse_down(&self, event: &NSEvent) {
            trace_scope!("mouseDown:");
            // The activation click may arrive before windowDidBecomeKey.
            // Preserve native Command-drag without raising a background window.
            let window = self.window();
            let first = FIRST_MOUSE.take() == Some(unsafe { event.eventNumber() });
            crate::platform::scroll_touch::set_press_raised_window(first || !window.isKeyWindow());
            if unsafe { window.attachedSheet() }.is_none() {
                if !window.isKeyWindow() && !event_mods(event).state().super_key() {
                    window.makeKeyAndOrderFront(None);
                }
                let _ = window.makeFirstResponder(Some(self));
            }
            self.enter_if_needed();
            let seq = LEFT_PRESS_SEQ.with(|counter| {
                let next = counter.get().wrapping_add(1).max(1);
                counter.set(next);
                next
            });
            LAST_LEFT_PRESS.with(|slot| {
                slot.set(Some((
                    unsafe { event.windowNumber() },
                    seq,
                    unsafe { event.clickCount() },
                )));
            });
            let mut gesture = self.ivars().force_click.get();
            gesture.press();
            self.ivars().force_click.set(gesture);
            self.mouse_motion(event);
            self.mouse_click(event, ElementState::Pressed);
        }

        #[method(mouseUp:)]
        fn mouse_up(&self, event: &NSEvent) {
            trace_scope!("mouseUp:");
            self.mouse_motion(event);
            let mut gesture = self.ivars().force_click.get();
            let forced = gesture.release();
            self.ivars().force_click.set(gesture);
            if forced {
                self.force_event(ElementState::Released);
            } else {
                self.mouse_click(event, ElementState::Released);
            }
            self.release_held_no_drag(event);
        }

        #[method(rightMouseDown:)]
        fn right_mouse_down(&self, event: &NSEvent) {
            trace_scope!("rightMouseDown:");
            self.mouse_motion(event);
            self.mouse_click(event, ElementState::Pressed);
        }

        #[method(rightMouseUp:)]
        fn right_mouse_up(&self, event: &NSEvent) {
            trace_scope!("rightMouseUp:");
            self.mouse_motion(event);
            self.mouse_click(event, ElementState::Released);
            self.release_held_no_drag(event);
        }

        #[method(otherMouseDown:)]
        fn other_mouse_down(&self, event: &NSEvent) {
            trace_scope!("otherMouseDown:");
            let mtm = MainThreadMarker::from(self);
            let window = self.window();
            if !unsafe { NSApplication::sharedApplication(mtm).isActive() }
                || !window_under_pointer(&window)
            {
                return;
            }
            self.mouse_motion(event);
            self.mouse_click(event, ElementState::Pressed);
        }

        #[method(otherMouseUp:)]
        fn other_mouse_up(&self, event: &NSEvent) {
            trace_scope!("otherMouseUp:");
            self.mouse_motion(event);
            self.mouse_click(event, ElementState::Released);
            self.release_held_no_drag(event);
        }

        // No tracing on these because that would be overly verbose

        #[method(mouseMoved:)]
        fn mouse_moved(&self, event: &NSEvent) {
            if window_under_pointer(&self.window()) {
                self.enter_if_needed();
                self.mouse_motion(event);
            } else {
                self.stop_hover();
            }
        }

        #[method(mouseDragged:)]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.mouse_motion(event);
        }

        #[method(rightMouseDragged:)]
        fn right_mouse_dragged(&self, event: &NSEvent) {
            self.mouse_motion(event);
        }

        #[method(otherMouseDragged:)]
        fn other_mouse_dragged(&self, event: &NSEvent) {
            self.mouse_motion(event);
        }

        #[method(mouseEntered:)]
        fn mouse_entered(&self, event: &NSEvent) {
            trace_scope!("mouseEntered:");
            if window_under_pointer(&self.window()) {
                self.enter_if_needed();
                // Entry may be the only event when the pointer stops just
                // inside an inactive window. CursorEntered has no position.
                // Leave held-button motion to the native drag events.
                if unsafe { NSEvent::pressedMouseButtons() } == 0 {
                    self.mouse_motion(event);
                }
            }
        }

        #[method(mouseExited:)]
        fn mouse_exited(&self, _event: &NSEvent) {
            trace_scope!("mouseExited:");
            self.stop_hover();
            self.ivars().pointer_inside.set(false);
            if !self.window().isKeyWindow() {
                self.reset_modifiers();
            }
            self.cancel_force_click();
            self.ivars().wheel.take();

            self.queue_event(WindowEvent::CursorLeft {
                device_id: DEVICE_ID,
            });
        }

        #[method(scrollWheel:)]
        fn scroll_wheel(&self, event: &NSEvent) {
            trace_scope!("scrollWheel:");

            let delta = {
                let (x, y) = unsafe { (event.scrollingDeltaX(), event.scrollingDeltaY()) };
                if unsafe { event.hasPreciseScrollingDeltas() } {
                    // prev: in points, as macOS gives them. iced takes pixel
                    // deltas as points, so on a Retina display device pixels
                    // scrolled twice as far as the fingers moved.
                    MouseScrollDelta::PixelDelta(PhysicalPosition::new(x, y))
                } else {
                    MouseScrollDelta::LineDelta(x as f32, y as f32)
                }
            };

            let touch_phase = unsafe { event.phase().0 };
            let momentum_phase = unsafe { event.momentumPhase().0 };
            let cmd_held = event_mods(event).state.super_key();
            let allows_zoom = {
                let mut gate = self.ivars().scroll_zoom_gate.get();
                let allowed = gate.allows_command_zoom(touch_phase, momentum_phase, cmd_held);
                self.ivars().scroll_zoom_gate.set(gate);
                allowed
            };

            // Keep raw input in the timing recorder and device event. Only
            // scale the window event, once, for both paced and immediate input.
            let mut wheel = self.ivars().wheel.get();
            let position = unsafe { event.locationInWindow() };
            let travel = wheel.scroll(
                delta,
                unsafe { event.timestamp() },
                (position.x, position.y),
                touch_phase,
                momentum_phase,
                cmd_held,
            );
            self.ivars().wheel.set(wheel);
            self.begin_scroll(event, delta, None, allows_zoom);
            if self.ivars().captured.borrow().is_none() {
                crate::platform::pinch::set_pinch_active(false);
                crate::platform::pinch::set_wheel_zoom_allowed(allows_zoom);
                crate::platform::scroll_touch::set_touch(
                    crate::platform::scroll_touch::from_phases(touch_phase, momentum_phase),
                );
            }
            self.motion(event, true);

            // The "momentum phase," if any, has higher priority than touch phase (the two should
            // be mutually exclusive anyhow, which is why the API is rather incoherent). If no momentum
            // phase is recorded (or rather, the started/ended cases of the momentum phase) then we
            // report the touch phase.
            #[allow(non_upper_case_globals)]
            let phase = match unsafe { event.momentumPhase() } {
                NSEventPhase::MayBegin | NSEventPhase::Began => TouchPhase::Started,
                NSEventPhase::Ended | NSEventPhase::Cancelled => TouchPhase::Ended,
                _ => match unsafe { event.phase() } {
                    NSEventPhase::MayBegin | NSEventPhase::Began => TouchPhase::Started,
                    NSEventPhase::Ended | NSEventPhase::Cancelled => TouchPhase::Ended,
                    _ => TouchPhase::Moved,
                },
            };

            self.update_modifiers(event, false);

            self.ivars().app_delegate.maybe_queue_device_event(DeviceEvent::MouseWheel { delta });
            self.queue_gesture_event(WindowEvent::MouseWheel {
                device_id: DEVICE_ID,
                delta: travel,
                phase,
            });
            self.finish_scroll();
        }

        #[method(magnifyWithEvent:)]
        fn magnify_with_event(&self, event: &NSEvent) {
            trace_scope!("magnifyWithEvent:");
            self.ivars().wheel.take();

            #[allow(non_upper_case_globals)]
            let phase = match unsafe { event.phase() } {
                NSEventPhase::Began => TouchPhase::Started,
                NSEventPhase::Changed => TouchPhase::Moved,
                NSEventPhase::Cancelled => TouchPhase::Cancelled,
                NSEventPhase::Ended => TouchPhase::Ended,
                _ => { self.mouse_motion(event); return; },
            };

            let magnification = unsafe { event.magnification() };
            self.begin_scroll(
                event,
                MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 0.0)),
                Some(magnification),
                true,
            );
            if self.ivars().captured.borrow().is_none() {
                crate::platform::pinch::set_pinch_active(true);
                crate::platform::pinch::set_wheel_zoom_allowed(true);
            }
            self.motion(event, true);
            self.queue_gesture_event(WindowEvent::PinchGesture {
                device_id: DEVICE_ID,
                delta: magnification,
                phase,
            });
            // iced has no pinch event and drops this one, so prev also sends
            // the pinch as the Command-scroll it zooms with.
            self.queue_pinch_as_command_scroll(magnification);
            self.finish_scroll();
        }

        #[method(smartMagnifyWithEvent:)]
        fn smart_magnify_with_event(&self, event: &NSEvent) {
            trace_scope!("smartMagnifyWithEvent:");

            self.mouse_motion(event);

            self.queue_event(WindowEvent::DoubleTapGesture {
                device_id: DEVICE_ID,
            });
        }

        #[method(rotateWithEvent:)]
        fn rotate_with_event(&self, event: &NSEvent) {
            trace_scope!("rotateWithEvent:");

            self.mouse_motion(event);

            #[allow(non_upper_case_globals)]
            let phase = match unsafe { event.phase() } {
                NSEventPhase::Began => TouchPhase::Started,
                NSEventPhase::Changed => TouchPhase::Moved,
                NSEventPhase::Cancelled => TouchPhase::Cancelled,
                NSEventPhase::Ended => TouchPhase::Ended,
                _ => return,
            };

            self.queue_event(WindowEvent::RotationGesture {
                device_id: DEVICE_ID,
                delta: unsafe { event.rotation() },
                phase,
            });
        }

        #[method(pressureChangeWithEvent:)]
        fn pressure_change_with_event(&self, event: &NSEvent) {
            trace_scope!("pressureChangeWithEvent:");

            if !self.window_active_for_lookup() {
                self.cancel_force_click();
                return;
            }

            self.queue_event(WindowEvent::TouchpadPressure {
                device_id: DEVICE_ID,
                pressure: unsafe { event.pressure() },
                stage: unsafe { event.stage() } as i64,
            });

            let mut gesture = self.ivars().force_click.get();
            let forced = gesture.pressure(unsafe { event.stage() } as i64);
            self.ivars().force_click.set(gesture);
            if forced {
                self.mouse_motion(event);
                self.force_event(ElementState::Pressed);
            }
        }

        // Three-finger tap and mouse-utility "Look Up" actions arrive via
        // `quickLookWithEvent:` on macOS; route them through the same Look Up
        // trigger as Force Click at the event's pointer location, but only
        // while this app is active and this window is key and unobstructed.
        #[method(quickLookWithEvent:)]
        fn quick_look_with_event(&self, event: &NSEvent) {
            trace_scope!("quickLookWithEvent:");
            if !self.window_active_for_lookup() {
                self.cancel_force_click();
                return;
            }
            self.mouse_motion(event);
            self.force_event(ElementState::Pressed);
        }

        // Allows us to receive Ctrl-Tab and Ctrl-Esc.
        // Note that this *doesn't* help with any missing Cmd inputs.
        // https://github.com/chromium/chromium/blob/a86a8a6bcfa438fa3ac2eba6f02b3ad1f8e0756f/ui/views/cocoa/bridged_content_view.mm#L816
        #[method(_wantsKeyDownForEvent:)]
        fn wants_key_down_for_event(&self, _event: &NSEvent) -> bool {
            trace_scope!("_wantsKeyDownForEvent:");
            true
        }

        #[method(acceptsFirstMouse:)]
        fn accepts_first_mouse(&self, event: Option<&NSEvent>) -> bool {
            trace_scope!("acceptsFirstMouse:");
            // AppKit asks before it brings the window forward, and the press
            // can come after that.
            if !(self.window().isKeyWindow() && self.app_active()) {
                FIRST_MOUSE.set(event.map(|event| unsafe { event.eventNumber() }));
            }
            self.ivars().accepts_first_mouse
        }
    }
);

/// Marks a key press as being interpreted until dropped, whatever happens
/// inside.
struct KeyDown<'a> {
    flag: &'a Cell<bool>,
    before: bool,
}

impl<'a> KeyDown<'a> {
    fn start(flag: &'a Cell<bool>) -> Self {
        Self { flag, before: flag.replace(true) }
    }
}

impl Drop for KeyDown<'_> {
    fn drop(&mut self) {
        self.flag.set(self.before);
    }
}

fn tracking_options() -> [NSTrackingAreaOptions; 2] {
    [
        NSTrackingAreaOptions::NSTrackingMouseEnteredAndExited
            | NSTrackingAreaOptions::NSTrackingMouseMoved
            | NSTrackingAreaOptions::NSTrackingEnabledDuringMouseDrag
            | NSTrackingAreaOptions::NSTrackingActiveAlways,
        NSTrackingAreaOptions::NSTrackingCursorUpdate
            | NSTrackingAreaOptions::NSTrackingActiveInKeyWindow,
    ]
}

fn hover_point(point: NSPoint, size: NSSize, on_top: impl FnOnce() -> bool) -> Option<NSPoint> {
    ((0.0..size.width).contains(&point.x)
        && (0.0..size.height).contains(&point.y)
        && on_top()).then_some(point)
}

impl WinitView {
    /// Deletes the character before the cursor, as the Delete key does.
    fn queue_backspace(&self) {
        use crate::keyboard::PhysicalKey;
        for state in [ElementState::Pressed, ElementState::Released] {
            self.queue_event(WindowEvent::KeyboardInput {
                device_id: DEVICE_ID,
                event: KeyEvent {
                    physical_key: PhysicalKey::Code(KeyCode::Backspace),
                    logical_key: Key::Named(NamedKey::Backspace),
                    text: None,
                    location: KeyLocation::Standard,
                    state,
                    repeat: false,
                    platform_specific: KeyEventExtra {
                        text_with_all_modifiers: None,
                        key_without_modifiers: Key::Named(NamedKey::Backspace),
                    },
                },
                is_synthetic: false,
            });
        }
    }

    /// prev: sends the application Command and `character` (virtual key
    /// `key_code`), for an edit command from the menu bar. When the menu
    /// item's key equivalent chose it, that key press is the current
    /// event and goes on as it is; chosen with the mouse, a press and
    /// release are made, then the real modifier state is sent again.
    fn edit_key(&self, character: &str, key_code: u16) {
        use objc2_app_kit::{NSEventModifierFlags, NSEventType};
        let mtm = MainThreadMarker::from(self);
        let app = NSApplication::sharedApplication(mtm);
        if let Some(event) = app.currentEvent() {
            if unsafe { event.r#type() } == NSEventType::KeyDown {
                let _: () = unsafe { objc2::msg_send![self, keyDown: &*event] };
                return;
            }
        }
        let characters = NSString::from_str(character);
        let window_number = unsafe { self.window().windowNumber() };
        let make = |kind: NSEventType, flags: NSEventModifierFlags| unsafe {
            NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind,
                NSPoint::new(0.0, 0.0),
                flags,
                0.0,
                window_number,
                None,
                &characters,
                &characters,
                false,
                key_code,
            )
        };
        let command = NSEventModifierFlags::NSEventModifierFlagCommand;
        if let Some(down) = make(NSEventType::KeyDown, command) {
            let _: () = unsafe { objc2::msg_send![self, keyDown: &*down] };
        }
        if let Some(up) = make(NSEventType::KeyUp, command) {
            let _: () = unsafe { objc2::msg_send![self, keyUp: &*up] };
        }
        let now = unsafe { NSEvent::modifierFlags_class() };
        if let Some(flags) = make(NSEventType::FlagsChanged, now) {
            self.update_modifiers(&flags, true);
        }
    }

    pub(super) fn new(
        app_delegate: &ApplicationDelegate,
        window: &WinitWindow,
        accepts_first_mouse: bool,
        option_as_alt: OptionAsAlt,
    ) -> Retained<Self> {
        let mtm = MainThreadMarker::from(window);
        let this = mtm.alloc().set_ivars(ViewState {
            app_delegate: app_delegate.retain(),
            force_click: Cell::default(),
            scroll_zoom_gate: Cell::default(),
            wheel: Cell::default(),
            pacing_enabled: Default::default(),
            link: Default::default(),
            expiry: Default::default(),
            captured: Default::default(),
            pending: Default::default(),
            cursor_state: Default::default(),
            ime_position: Default::default(),
            ime_size: Default::default(),
            modifiers: Default::default(),
            phys_modifiers: Default::default(),
            tracking_areas: Default::default(),
            hover_timer: Default::default(),
            pointer_inside: Cell::new(false),
            ime_state: Default::default(),
            input_source: Default::default(),
            ime_allowed: Default::default(),
            in_key_down: Default::default(),
            forward_key_to_app: Default::default(),
            marked_text: Default::default(),
            accepts_first_mouse,
            _ns_window: WeakId::new(&window.retain()),
            window_id: window.id(),
            option_as_alt: Cell::new(option_as_alt),
            no_drag_signature: RefCell::new(None),
            no_drag_views: RefCell::new(Vec::new()),
            no_drag_held: RefCell::new(None),
            no_drag_retired: RefCell::new(Vec::new()),
        });
        let this: Retained<Self> = unsafe { msg_send_id![super(this), init] };

        this.setPostsFrameChangedNotifications(true);
        let notification_center = unsafe { NSNotificationCenter::defaultCenter() };
        unsafe {
            notification_center.addObserver_selector_name_object(
                &this,
                sel!(frameDidChange:),
                Some(NSViewFrameDidChangeNotification),
                Some(&this),
            )
        }

        *this.ivars().input_source.borrow_mut() = this.current_input_source();

        this
    }

    fn window(&self) -> Retained<WinitWindow> {
        // TODO: Simply use `window` property on `NSView`.
        // That only returns a window _after_ the view has been attached though!
        // (which is incompatible with `frameDidChange:`)
        //
        // unsafe { msg_send_id![self, window] }
        self.ivars()._ns_window.load().expect("view to have a window")
    }

    fn queue_gesture_event(&self, event: WindowEvent) {
        if let Some(sample) = self.ivars().captured.borrow_mut().as_mut() {
            sample.events.push(event);
            return;
        }
        self.queue_event(event);
    }

    fn queue_event(&self, event: WindowEvent) {
        self.ivars().app_delegate.maybe_queue_window_event(self.window().id(), event);
    }

    fn scale_factor(&self) -> f64 {
        self.window().backingScaleFactor() as f64
    }

    fn is_ime_enabled(&self) -> bool {
        !matches!(self.ivars().ime_state.get(), ImeState::Disabled)
    }

    fn current_input_source(&self) -> String {
        self.inputContext()
            .expect("input context")
            .selectedKeyboardInputSource()
            .map(|input_source| input_source.to_string())
            .unwrap_or_default()
    }

    fn pointer_in_view(&self) -> Option<NSPoint> {
        let window = self.ivars()._ns_window.load()?;
        if !window.isVisible() {
            return None;
        }
        let mouse = unsafe { window.mouseLocationOutsideOfEventStream() };
        let point = self.convertPoint_fromView(mouse, None);
        hover_point(point, self.bounds().size, || window_under_pointer(&window))
    }

    pub(super) fn apply_cursor_now(&self) {
        if self.pointer_in_view().is_none() {
            if self.ivars().hover_timer.borrow().is_some()
                || CURSOR_OWNER.get().is_some_and(|owner| owner.id == self.ivars().window_id)
            {
                self.stop_hover();
            }
            return;
        }
        let cursor = self.effective_cursor();
        let background = !self.app_active();
        let hand = is_hand(&cursor);
        if background && !hand {
            // No hidden cursor or editing tools over a background window.
            if CURSOR_OWNER.get().is_some_and(|owner| owner.background) {
                unsafe { default_cursor().set() };
            }
            set_hand_owner(None);
            return;
        }
        if background {
            self.watch_hover();
        }
        let owner = hand.then_some(HandOwner { id: self.ivars().window_id, background });
        if set_hand_owner(owner) {
            unsafe { cursor.set() };
        }
    }

    fn app_active(&self) -> bool {
        unsafe { NSApplication::sharedApplication(MainThreadMarker::from(self)).isActive() }
    }

    pub(super) fn release_hand(&self) {
        if is_hand(&self.cursor_icon()) {
            self.set_cursor_icon(default_cursor());
        }
        let current = unsafe { NSCursor::currentCursor() };
        release_owned_hand(self.ivars().window_id, &current, |background| {
            // Once outside, let WindowServer restore the destination app's
            // cursor. Never write a background arrow across that boundary.
            if (!background && self.app_active()) || self.pointer_in_view().is_some() {
                unsafe { default_cursor().set() };
            }
        });
    }

    pub(super) fn cursor_icon(&self) -> Retained<NSCursor> {
        self.ivars().cursor_state.borrow().cursor.clone()
    }

    pub(super) fn cursor_visible(&self) -> bool {
        self.ivars().cursor_state.borrow().visible
    }

    pub(super) fn effective_cursor(&self) -> Retained<NSCursor> {
        if self.cursor_visible() { self.cursor_icon() } else { invisible_cursor() }
    }

    pub(super) fn set_cursor_icon(&self, icon: Retained<NSCursor>) {
        let mut cursor_state = self.ivars().cursor_state.borrow_mut();
        cursor_state.cursor = icon;
    }

    /// Set whether the cursor should be visible or not.
    ///
    /// Returns whether the state changed.
    pub(super) fn set_cursor_visible(&self, visible: bool) -> bool {
        let mut cursor_state = self.ivars().cursor_state.borrow_mut();
        if visible != cursor_state.visible {
            cursor_state.visible = visible;
            true
        } else {
            false
        }
    }

    pub(super) fn set_ime_allowed(&self, ime_allowed: bool) {
        if self.ivars().ime_allowed.get() == ime_allowed {
            return;
        }
        self.ivars().ime_allowed.set(ime_allowed);
        if self.ivars().ime_allowed.get() {
            return;
        }

        // Clear markedText
        *self.ivars().marked_text.borrow_mut() = NSMutableAttributedString::new();

        if self.ivars().ime_state.get() != ImeState::Disabled {
            self.ivars().ime_state.set(ImeState::Disabled);
            self.queue_event(WindowEvent::Ime(Ime::Disabled));
        }
    }

    pub(super) fn set_ime_cursor_area(&self, position: NSPoint, size: NSSize) {
        self.ivars().ime_position.set(position);
        self.ivars().ime_size.set(size);
        let input_context = self.inputContext().expect("input context");
        input_context.invalidateCharacterCoordinates();
    }

    pub(super) fn cancel_force_click(&self) {
        let mut gesture = self.ivars().force_click.get();
        gesture.cancel();
        self.ivars().force_click.set(gesture);
    }

    fn window_active_for_lookup(&self) -> bool {
        let window = self.window();
        self.app_active() && window.isKeyWindow() && window_under_pointer(&window)
    }

    fn force_event(&self, state: ElementState) {
        self.queue_event(WindowEvent::MouseInput {
            device_id: DEVICE_ID,
            state,
            button: MouseButton::Other(crate::platform::force_click::BUTTON),
        });
    }

    /// Reset modifiers and emit a synthetic ModifiersChanged event if deemed necessary.
    pub(super) fn reset_modifiers(&self) {
        if !self.ivars().modifiers.get().state().is_empty() {
            self.ivars().modifiers.set(Modifiers::default());
            self.queue_event(WindowEvent::ModifiersChanged(self.ivars().modifiers.get()));
        }
    }

    /// Sends a trackpad pinch as a Command-scroll, which prev zooms with
    /// about the pointer, as Preview does a pinch; only while prev says the
    /// pointer is over something a pinch zooms (`platform::pinch`), so
    /// lists and sliders elsewhere stay put. The view grows by
    /// `1 + magnification`, as in Preview: prev zooms by 1.1 for each 3
    /// points of Command-scroll (`LINE_SCROLL_ZOOM` and
    /// `PIXELS_PER_ZOOM_STEP` in its PDF and image canvases), and iced hands
    /// pixel deltas on as they come. For the scroll Command alone is held,
    /// whatever other keys are, and then the keys held before come back;
    /// the view's own record of the modifiers is left alone.
    fn queue_pinch_as_command_scroll(&self, magnification: f64) {
        let factor = 1.0 + magnification;
        if magnification == 0.0
            || !factor.is_finite()
            || factor <= 0.0
            || !crate::platform::pinch::zooms()
        {
            return;
        }
        let pixels = 3.0 * factor.ln() / 1.1f64.ln();
        let held = self.ivars().modifiers.get();
        let changed = held.state() != ModifiersState::SUPER;
        if changed {
            let command = Modifiers::from(ModifiersState::SUPER);
            self.queue_gesture_event(WindowEvent::ModifiersChanged(command));
        }
        self.queue_gesture_event(WindowEvent::MouseWheel {
            device_id: DEVICE_ID,
            delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, pixels)),
            phase: TouchPhase::Moved,
        });
        if changed {
            self.queue_gesture_event(WindowEvent::ModifiersChanged(held));
        }
    }

    pub(super) fn set_option_as_alt(&self, value: OptionAsAlt) {
        self.ivars().option_as_alt.set(value)
    }

    pub(super) fn option_as_alt(&self) -> OptionAsAlt {
        self.ivars().option_as_alt.get()
    }

    pub(super) fn set_title_bar_drag_regions(
        &self,
        draggable: bool,
        bar_height: f32,
        no_drag_rects: &[[f32; 4]],
    ) {
        let Some(window) = self.ivars()._ns_window.load() else {
            return;
        };
        let bounds = self.bounds();
        let view_w = bounds.size.width.max(0.0);
        let view_h = bounds.size.height.max(0.0);
        if view_w <= 0.0 || view_h <= 0.0 {
            return;
        }
        let frame = window.frame();
        let content = unsafe { window.contentLayoutRect() };
        let native_titlebar_h = (frame.size.height - content.size.height).max(0.0);
        let bar_h = f64::from(bar_height.max(0.0)).min(view_h);
        // Extend the below-bar exclusion past AppKit's unified titlebar frame
        // (66 pt on macOS 27 vs Cove's 54 pt reading bar) so the markup row,
        // tab strip, and top of the document canvas never drag the window.
        let guard_bottom = (native_titlebar_h + 12.0)
            .max(bar_h + 32.0)
            .min(view_h);

        let effective_draggable = draggable
            && !window.styleMask().contains(NSWindowStyleMask::FullScreen)
            && unsafe { window.isMovable() };

        let mut quantized: Vec<[i32; 4]> = Vec::new();
        if !effective_draggable {
            let w = view_w.ceil() as i32;
            let h = guard_bottom.ceil() as i32;
            if w > 0 && h > 0 {
                quantized.push([0, 0, w, h]);
            }
        } else {
            for &[x, y, w, h] in no_drag_rects {
                if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() {
                    continue;
                }
                let x0 = f64::from(x).clamp(0.0, view_w).floor() as i32;
                let y0 = f64::from(y).clamp(0.0, guard_bottom).floor() as i32;
                let x1 = f64::from(x + w).clamp(0.0, view_w).ceil() as i32;
                let y1 = f64::from(y + h).clamp(0.0, guard_bottom).ceil() as i32;
                if x1 > x0 && y1 > y0 {
                    quantized.push([x0, y0, x1 - x0, y1 - y0]);
                }
            }
            let by0 = bar_h.floor() as i32;
            let by1 = guard_bottom.ceil() as i32;
            let bw = view_w.ceil() as i32;
            if bw > 0 && by1 > by0 {
                quantized.push([0, by0, bw, by1 - by0]);
            }
            quantized.sort_unstable();
            quantized.dedup();
        }

        let sig = (effective_draggable, quantized);
        if self.ivars().no_drag_signature.borrow().as_ref() == Some(&sig) {
            *self.ivars().no_drag_held.borrow_mut() = None;
            return;
        }
        // A button is down: its release goes to the view its press went to,
        // which must still be in place to hand it on. Rebuild once it is up.
        if unsafe { NSEvent::pressedMouseButtons() } != 0 {
            *self.ivars().no_drag_held.borrow_mut() = Some(sig);
            return;
        }
        *self.ivars().no_drag_held.borrow_mut() = None;
        self.rebuild_no_drag(sig);
    }

    /// A mouse button has come up: punch-outs held back while it was down
    /// go in now, unless another button is still down.
    fn release_held_no_drag(&self, event: &NSEvent) {
        let button = unsafe { event.buttonNumber() };
        let this = if (0..usize::BITS as isize).contains(&button) {
            1usize << button
        } else {
            0
        };
        if unsafe { NSEvent::pressedMouseButtons() } & !this != 0 {
            return;
        }
        let held = self.ivars().no_drag_held.borrow_mut().take();
        if let Some(sig) = held {
            self.rebuild_no_drag(sig);
        }
    }

    fn rebuild_no_drag(&self, sig: (bool, Vec<[i32; 4]>)) {
        let mtm = MainThreadMarker::from(self);
        let mut views = self.ivars().no_drag_views.borrow_mut();
        let mut retired = self.ivars().no_drag_retired.borrow_mut();
        retired.clear();
        for old in views.drain(..) {
            unsafe { old.removeFromSuperview() };
            retired.push(old);
        }
        drop(retired);
        for &[x, y, w, h] in &sig.1 {
            let rect = NSRect::new(
                NSPoint::new(f64::from(x), f64::from(y)),
                NSSize::new(f64::from(w), f64::from(h)),
            );
            let blocker = WinitNoDragView::new(mtm, rect);
            unsafe { self.addSubview(&blocker) };
            views.push(blocker);
        }
        drop(views);
        *self.ivars().no_drag_signature.borrow_mut() = Some(sig);
    }

    /// Update modifiers if `event` has something different
    fn update_modifiers(&self, ns_event: &NSEvent, is_flags_changed_event: bool) {
        use ElementState::{Pressed, Released};

        let current_modifiers = super::event::input_mods(
            unsafe { ns_event.r#type() },
            unsafe { ns_event.modifierFlags() },
            || (!self.window().isKeyWindow()).then(|| unsafe { NSEvent::modifierFlags_class() }),
        );
        let prev_modifiers = self.replace_modifiers(current_modifiers);

        // This function was called form the flagsChanged event, which is triggered
        // when the user presses/releases a modifier even if the same kind of modifier
        // has already been pressed.
        //
        // When flags changed event has key code of zero it means that event doesn't carry any key
        // event, thus we can't generate regular presses based on that. The `ModifiersChanged`
        // later will work though, since the flags are attached to the event and contain valid
        // information.
        'send_event: {
            if is_flags_changed_event && unsafe { ns_event.keyCode() } != 0 {
                let scancode = unsafe { ns_event.keyCode() };
                let physical_key = scancode_to_physicalkey(scancode as u32);

                let logical_key = code_to_key(physical_key, scancode);
                // Ignore processing of unknown modifiers because we can't determine whether
                // it was pressed or release reliably.
                //
                // Furthermore, sometimes normal keys are reported inside flagsChanged:, such as
                // when holding Caps Lock while pressing another key, see:
                // https://github.com/alacritty/alacritty/issues/8268
                let Some(event_modifier) = key_to_modifier(&logical_key) else {
                    break 'send_event;
                };

                let mut event = KeyEvent {
                    location: code_to_location(physical_key),
                    logical_key: logical_key.clone(),
                    physical_key,
                    repeat: false,
                    // We'll correct this later.
                    state: Pressed,
                    text: None,
                    platform_specific: KeyEventExtra {
                        text_with_all_modifiers: None,
                        key_without_modifiers: logical_key.clone(),
                    },
                };

                let location_mask = ModLocationMask::from_location(event.location);

                let mut phys_mod_state = self.ivars().phys_modifiers.borrow_mut();
                let phys_mod =
                    phys_mod_state.entry(logical_key).or_insert(ModLocationMask::empty());

                let is_active = current_modifiers.state().contains(event_modifier);
                let mut events = VecDeque::with_capacity(2);

                // There is no API for getting whether the button was pressed or released
                // during this event. For this reason we have to do a bit of magic below
                // to come up with a good guess whether this key was pressed or released.
                // (This is not trivial because there are multiple buttons that may affect
                // the same modifier)
                if !is_active {
                    event.state = Released;
                    if phys_mod.contains(ModLocationMask::LEFT) {
                        let mut event = event.clone();
                        event.location = KeyLocation::Left;
                        event.physical_key = get_left_modifier_code(&event.logical_key).into();
                        events.push_back(WindowEvent::KeyboardInput {
                            device_id: DEVICE_ID,
                            event,
                            is_synthetic: false,
                        });
                    }
                    if phys_mod.contains(ModLocationMask::RIGHT) {
                        event.location = KeyLocation::Right;
                        event.physical_key = get_right_modifier_code(&event.logical_key).into();
                        events.push_back(WindowEvent::KeyboardInput {
                            device_id: DEVICE_ID,
                            event,
                            is_synthetic: false,
                        });
                    }
                    *phys_mod = ModLocationMask::empty();
                } else {
                    if *phys_mod == location_mask {
                        // Here we hit a contradiction:
                        // The modifier state was "changed" to active,
                        // yet the only pressed modifier key was the one that we
                        // just got a change event for.
                        // This seemingly means that the only pressed modifier is now released,
                        // but at the same time the modifier became active.
                        //
                        // But this scenario is possible if we released modifiers
                        // while the application was not in focus. (Because we don't
                        // get informed of modifier key events while the application
                        // is not focused)

                        // In this case we prioritize the information
                        // about the current modifier state which means
                        // that the button was pressed.
                        event.state = Pressed;
                    } else {
                        phys_mod.toggle(location_mask);
                        let is_pressed = phys_mod.contains(location_mask);
                        event.state = if is_pressed { Pressed } else { Released };
                    }

                    events.push_back(WindowEvent::KeyboardInput {
                        device_id: DEVICE_ID,
                        event,
                        is_synthetic: false,
                    });
                }

                drop(phys_mod_state);

                for event in events {
                    self.queue_event(event);
                }
            }
        }

        if prev_modifiers == current_modifiers {
            return;
        }

        self.queue_event(WindowEvent::ModifiersChanged(self.ivars().modifiers.get()));
    }

    fn mouse_click(&self, event: &NSEvent, button_state: ElementState) {
        let button = mouse_button(event);

        self.update_modifiers(event, false);

        self.queue_event(WindowEvent::MouseInput {
            device_id: DEVICE_ID,
            state: button_state,
            button,
        });
    }

    // Entry while covered is filtered out. AppKit may then deliver only
    // movement or a click when the window is exposed under the pointer.
    fn enter_if_needed(&self) {
        if !self.ivars().pointer_inside.replace(true) {
            self.queue_event(WindowEvent::CursorEntered { device_id: DEVICE_ID });
            // Some readers clear modifiers on exit. AppKit sends no new
            // flagsChanged: if Command stayed down throughout the round trip.
            let modifiers = self.ivars().modifiers.get();
            if modifiers.state().super_key() {
                self.queue_event(WindowEvent::ModifiersChanged(modifiers));
            }
        }
    }

    fn replace_modifiers(&self, flags: Modifiers) -> Modifiers {
        let previous = self.ivars().modifiers.replace(flags);
        if previous.state().super_key()
            && !flags.state().super_key()
            && self.ivars().hover_timer.borrow().is_some()
        {
            self.stop_hover();
            // A second stationary press has no mouseEntered: to start a
            // new watch. Arm it only if the pointer still belongs here.
            self.track_pointer();
        }
        previous
    }

    // Only the key window receives flagsChanged. ActiveAlways does not
    // deliver cursorUpdate. Sample modifier state only over a non-key view,
    // without monitoring keyboard events in other apps.
    pub(super) fn track_pointer(&self) {
        if self.pointer_in_view().is_some() {
            self.watch_hover();
        } else {
            self.stop_hover();
        }
    }

    fn watch_hover(&self) {
        if self.ivars().hover_timer.borrow().is_some() {
            return;
        }
        let timer = unsafe {
            let timer = objc2_foundation::NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                1.0 / 30.0, self, sel!(coveHoverFlags:), None, true,
            );
            objc2_foundation::NSRunLoop::mainRunLoop()
                .addTimer_forMode(&timer, objc2_foundation::NSRunLoopCommonModes);
            timer
        };
        self.ivars().hover_timer.replace(Some(timer));
    }

    pub(super) fn cancel_hover_timer(&self) {
        if let Some(timer) = self.ivars().hover_timer.take() {
            unsafe { timer.invalidate() };
        }
    }

    pub(super) fn stop_hover(&self) {
        self.cancel_hover_timer();
        self.release_hand();
    }

    fn mouse_motion(&self, event: &NSEvent) {
        // Iced requests the current hand again on every batch of input.
        // Don't replay a stale icon here before it has hit-tested the point.
        self.motion(event, false);
        if !self.window().isKeyWindow() {
            self.track_pointer();
        }
    }

    fn motion(&self, event: &NSEvent, gesture_anchor: bool) {
        let window_point = unsafe { event.locationInWindow() };
        let view_point = self.convertPoint_fromView(window_point, None);
        let frame = self.frame();

        if view_point.x.is_sign_negative()
            || view_point.y.is_sign_negative()
            || view_point.x > frame.size.width
            || view_point.y > frame.size.height
        {
            let mouse_buttons_down = unsafe { NSEvent::pressedMouseButtons() };
            // The last drag sample may precede the actual off-window drop.
            if unsafe { event.r#type() } == objc2_app_kit::NSEventType::LeftMouseUp {
                self.stop_hover();
            } else if mouse_buttons_down == 0 {
                return;
            }
        }

        let view_point = LogicalPosition::new(view_point.x, view_point.y);

        self.update_modifiers(event, false);

        let moved = WindowEvent::CursorMoved {
            device_id: DEVICE_ID,
            position: view_point.to_physical(self.scale_factor()),
        };
        if gesture_anchor { self.queue_gesture_event(moved); } else { self.queue_event(moved); }
    }
}

/// Inactive tracking areas can report movement through a covering window.
pub(super) fn window_under_pointer(window: &NSWindow) -> bool {
    unsafe {
        NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(
            NSEvent::mouseLocation(), 0, MainThreadMarker::from(window),
        )
            == window.windowNumber()
    }
}

/// Get the mouse button from the NSEvent.
fn mouse_button(event: &NSEvent) -> MouseButton {
    // The buttonNumber property only makes sense for the mouse events:
    // NSLeftMouse.../NSRightMouse.../NSOtherMouse...
    // For the other events, it's always set to 0.
    // MacOS only defines the left, right and middle buttons, 3..=31 are left as generic buttons,
    // but 3 and 4 are very commonly used as Back and Forward by hardware vendors and applications.
    match unsafe { event.buttonNumber() } {
        0 => MouseButton::Left,
        1 => MouseButton::Right,
        2 => MouseButton::Middle,
        3 => MouseButton::Back,
        4 => MouseButton::Forward,
        n => MouseButton::Other(n as u16),
    }
}

// NOTE: to get option as alt working we need to rewrite events
// we're getting from the operating system, which makes it
// impossible to provide such events as extra in `KeyEvent`.
fn replace_event(event: &NSEvent, option_as_alt: OptionAsAlt) -> Retained<NSEvent> {
    let ev_mods = event_mods(event).state;
    let ignore_alt_characters = match option_as_alt {
        OptionAsAlt::OnlyLeft if lalt_pressed(event) => true,
        OptionAsAlt::OnlyRight if ralt_pressed(event) => true,
        OptionAsAlt::Both if ev_mods.alt_key() => true,
        _ => false,
    } && !ev_mods.control_key()
        && !ev_mods.super_key();

    if ignore_alt_characters {
        let ns_chars = unsafe {
            event.charactersIgnoringModifiers().expect("expected characters to be non-null")
        };

        unsafe {
            NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                event.r#type(),
                event.locationInWindow(),
                event.modifierFlags(),
                event.timestamp(),
                event.windowNumber(),
                None,
                &ns_chars,
                &ns_chars,
                event.isARepeat(),
                event.keyCode(),
            )
            .unwrap()
        }
    } else {
        event.copy()
    }
}

#[cfg(test)]
mod cursor_tests {
    use super::*;
    use crate::platform_impl::WindowId;
    use crate::window::CursorIcon;
    use super::super::cursor::cursor_from_icon;

    #[test]
    fn background_movement_is_tracked_without_taking_the_key_windows_cursor() {
        use NSTrackingAreaOptions as Flags;
        assert!(tracking_options().iter().any(|options| {
            options.contains(Flags::NSTrackingActiveAlways | Flags::NSTrackingMouseMoved)
                && !options.contains(Flags::NSTrackingCursorUpdate)
        }));
    }

    #[test]
    fn background_views_accept_the_first_click_by_default() {
        let attrs = super::super::window_delegate::PlatformSpecificWindowAttributes::default();
        assert!(attrs.accepts_first_mouse);
    }

    #[test]
    fn hover_only_watches_points_inside_the_frontmost_view_at_the_pointer() {
        let size = NSSize::new(320.0, 200.0);
        let inside = NSPoint::new(0.0, 199.5);
        assert_eq!(hover_point(inside, size, || true), Some(inside));
        assert!(hover_point(inside, size, || false).is_none());
        for point in [NSPoint::new(-0.1, 1.0), NSPoint::new(320.0, 0.0), NSPoint::new(1.0, 200.0)] {
            assert!(hover_point(point, size, || true).is_none());
        }
    }

    #[test]
    fn leaving_releases_only_the_hand_this_window_set() {
        let (first, second) = (WindowId(1), WindowId(2));
        assert_ne!(NSCursor::openHandCursor(), NSCursor::closedHandCursor());
        for (icon, hand) in [
            (CursorIcon::Grab, NSCursor::openHandCursor()),
            (CursorIcon::Grabbing, NSCursor::closedHandCursor()),
        ] {
            let current = cursor_from_icon(icon);
            assert_eq!(current, hand);
            let owner = Some(HandOwner { id: second, background: false });
            set_hand_owner(owner);
            let mut restored = 0;
            for id in [first, second, second] {
                release_owned_hand(id, &current, |_| {
                    assert_eq!(id, second);
                    restored += 1;
                });
            }
            assert_eq!(restored, 1);
            set_hand_owner(owner);
            release_owned_hand(second, &NSCursor::pointingHandCursor(), |_| panic!());
        }
    }
}
