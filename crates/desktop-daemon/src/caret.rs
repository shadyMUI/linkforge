//! Where the text cursor of the PC is, for the phone that controls it.
//!
//! The phone zooms to the place where the user types and follows it. Only
//! rectangles leave this module: no window title, field name or text is read.
//!
//! Three sources, from the cheapest: the classic Win32 caret, the caret object
//! of Active Accessibility (Chrome, Edge and other Chromium programs), and UI
//! Automation for the rest, for example the Windows search box. Chromium and
//! Firefox are never asked through UI Automation, which would switch on their
//! full accessibility mode.
//!
//! A program that hangs can block such a question. One thread, made once and
//! kept for the life of the daemon, asks them all; the capture and the input
//! never wait for it.

use core_proto::PcCaret;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

/// When to look after a click. The focus moves a moment after the click, and
/// a program may need longer the first time.
const TAP_SAMPLES: [Duration; 4] = [
    Duration::from_millis(120),
    Duration::from_millis(250),
    Duration::from_millis(450),
    Duration::from_millis(700),
];
/// Pause between two looks while the phone types or has just clicked.
const LIVELY_POLL: Duration = Duration::from_millis(120);
/// Pause between two looks otherwise.
const IDLE_POLL: Duration = Duration::from_millis(500);
/// How long a key or a click counts as recent.
const LIVELY_FOR: Duration = Duration::from_secs(2);
/// Moves below this part of the screen are not reported.
const MIN_MOVE: f32 = 0.001;
/// Height of a line of text when only the place of the click is known.
const LINE_HEIGHT: f32 = 0.022;

/// A rectangle in 0..1 of the primary screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl Area {
    /// Turn screen pixels into 0..1, or `None` when the place is off screen.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn from_pixels(left: f64, top: f64, width: f64, height: f64, screen: (u32, u32)) -> Option<Self> {
        let (screen_width, screen_height) = (f64::from(screen.0), f64::from(screen.1));
        if screen_width < 1.0 || screen_height < 1.0 || !(height > 0.0 && width >= 0.0) {
            return None;
        }
        let middle = (left + width / 2.0, top + height / 2.0);
        if !(0.0..=screen_width).contains(&middle.0) || !(0.0..=screen_height).contains(&middle.1) {
            return None;
        }
        Some(Self {
            x: (left / screen_width) as f32,
            y: (top / screen_height) as f32,
            width: (width / screen_width) as f32,
            height: (height / screen_height) as f32,
        })
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        (self.x..=self.x + self.width).contains(&x) && (self.y..=self.y + self.height).contains(&y)
    }

    fn same_line(&self, other: &Self) -> bool {
        let distance = (self.y + self.height / 2.0) - (other.y + other.height / 2.0);
        distance.abs() <= self.height.max(other.height) / 2.0
    }

    fn differs(&self, other: &Self) -> bool {
        (self.x - other.x).abs() > MIN_MOVE
            || (self.y - other.y).abs() > MIN_MOVE
            || (self.height - other.height).abs() > MIN_MOVE
    }
}

/// What one look at the focused window found.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Seen {
    /// The text cursor.
    caret: Option<Area>,
    /// The focused text field, when the program tells only that.
    field: Option<Area>,
    /// The mouse pointer has the shape for text.
    text_pointer: bool,
    /// The window answers only the expensive question, which was not asked.
    unknown: bool,
}

/// A finished left click of the phone.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tap {
    id: u32,
    x: f32,
    y: f32,
    at: Instant,
    step: usize,
    /// The text cursor before the click.
    before: Option<Area>,
}

/// Where a click put the text cursor, or `None` when it hit something else.
///
/// A chat program keeps its text box focused all the time, so a visible cursor
/// alone does not mean that the user clicked a text box. The address bar of
/// Chrome selects its text, puts the cursor at the start and opens a list that
/// takes the text pointer away, so a cursor that came to the line of the click
/// from another line counts as well. A move along the same line does not: the
/// "Send" button beside a chat box empties it.
fn tapped_text(seen: &Seen, tap: &Tap) -> Option<Area> {
    if let Some(caret) = seen.caret {
        let near_x = (caret.x - tap.x).abs() <= 0.1;
        let near_y =
            (caret.y + caret.height / 2.0 - tap.y).abs() <= (caret.height * 2.5).max(0.03);
        let in_field = seen.field.is_some_and(|field| field.contains(tap.x, tap.y));
        let came = tap.before.is_none_or(|before| !before.same_line(&caret));
        return (seen.text_pointer || in_field || (near_y && (near_x || came))).then_some(caret);
    }
    seen.field
        .filter(|field| field.contains(tap.x, tap.y))
        .map(|_| Area {
            x: tap.x,
            y: (tap.y - LINE_HEIGHT / 2.0).max(0.0),
            width: 0.0,
            height: LINE_HEIGHT,
        })
}

/// One stream that wants to know the text cursor.
#[derive(Debug)]
struct Watch {
    stream_id: u32,
    out: UnboundedSender<PcCaret>,
    tap: Option<Tap>,
    /// Last key or click of the phone.
    active_at: Option<Instant>,
    looked_at: Option<Instant>,
    /// Last report; the outer `None` means that nothing was reported yet.
    sent: Option<Option<Area>>,
}

impl Watch {
    fn new(stream_id: u32, out: UnboundedSender<PcCaret>) -> Self {
        Self {
            stream_id,
            out,
            tap: None,
            active_at: None,
            looked_at: None,
            sent: None,
        }
    }

    fn lively(&self, now: Instant) -> bool {
        self.active_at
            .is_some_and(|at| now.saturating_duration_since(at) < LIVELY_FOR)
    }

    /// When to look next.
    fn due(&self, now: Instant) -> Instant {
        let poll = match self.looked_at {
            Some(at) if self.lively(now) => at + LIVELY_POLL,
            Some(at) => at + IDLE_POLL,
            None => now,
        };
        match &self.tap {
            Some(tap) => {
                let step = TAP_SAMPLES.get(tap.step).copied().unwrap_or_default();
                poll.min(tap.at + step)
            }
            None => poll,
        }
    }

    /// Take in one look and return the message for the phone, if any.
    ///
    /// `asked` is the click that was waiting when the look began, at `began`: a
    /// newer one needs its own look. A look before the first sample still shows
    /// the old place of the cursor, so it says nothing about the click.
    fn note(
        &mut self,
        seen: &Seen,
        asked: Option<Tap>,
        began: Instant,
        now: Instant,
    ) -> Option<PcCaret> {
        self.looked_at = Some(now);
        if let (Some(tap), Some(asked)) = (self.tap, asked) {
            if tap.id == asked.id && began >= tap.at + TAP_SAMPLES[0] {
                if let Some(area) = tapped_text(seen, &tap) {
                    self.tap = None;
                    self.sent = Some(Some(area));
                    return Some(self.message(Some(area), tap.id));
                }
                // Counted from the start: a slow look uses up only one sample.
                let step = TAP_SAMPLES
                    .iter()
                    .filter(|sample| tap.at + **sample <= began)
                    .count();
                self.tap = (step < TAP_SAMPLES.len()).then_some(Tap { step, ..tap });
            }
        }
        if seen.unknown {
            return None;
        }
        let changed = match (&self.sent, &seen.caret) {
            (None, _) => true,
            (Some(None), None) => false,
            (Some(Some(old)), Some(new)) => old.differs(new),
            _ => true,
        };
        if !changed || (seen.caret.is_none() && seen.field.is_some()) {
            return None;
        }
        self.sent = Some(seen.caret);
        Some(self.message(seen.caret, 0))
    }

    fn message(&self, caret: Option<Area>, tap: u32) -> PcCaret {
        let area = caret.unwrap_or(Area {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        });
        PcCaret {
            stream_id: self.stream_id,
            visible: caret.is_some(),
            x: area.x,
            y: area.y,
            width: area.width,
            height: area.height,
            tap,
        }
    }
}

#[derive(Debug, Default)]
struct Shared {
    watch: Mutex<Option<Watch>>,
    wake: Condvar,
}

/// The one watcher of the daemon.
#[derive(Debug, Default)]
pub struct CaretWatcher {
    shared: Arc<Shared>,
    started: Mutex<bool>,
}

impl CaretWatcher {
    /// Report the text cursor to `out` until [`Self::stop`].
    ///
    /// Returns false when the system cannot tell where it is.
    pub fn start(&self, stream_id: u32, out: UnboundedSender<PcCaret>) -> bool {
        if !cfg!(windows) || !self.ensure_thread() {
            return false;
        }
        self.with_watch(|slot| *slot = Some(Watch::new(stream_id, out)));
        true
    }

    /// Stop the reports.
    pub fn stop(&self) {
        self.with_watch(|slot| *slot = None);
    }

    /// The phone finished a left click at a 0..1 position.
    pub fn tapped(&self, id: u32, x: f32, y: f32) {
        self.with_watch(|slot| {
            if let Some(watch) = slot {
                let at = Instant::now();
                watch.active_at = Some(at);
                watch.tap = (id != 0).then_some(Tap {
                    id,
                    x,
                    y,
                    at,
                    step: 0,
                    before: watch.sent.flatten(),
                });
            }
        });
    }

    /// The phone typed something.
    pub fn typed(&self) {
        self.with_watch(|slot| {
            if let Some(watch) = slot {
                watch.active_at = Some(Instant::now());
            }
        });
    }

    fn with_watch(&self, change: impl FnOnce(&mut Option<Watch>)) {
        if let Ok(mut slot) = self.shared.watch.lock() {
            change(&mut slot);
        }
        self.shared.wake.notify_all();
    }

    fn ensure_thread(&self) -> bool {
        let Ok(mut started) = self.started.lock() else {
            return false;
        };
        if !*started {
            let shared = Arc::clone(&self.shared);
            let spawned = std::thread::Builder::new()
                .name("pc-caret".to_owned())
                .spawn(move || watch_loop(&shared));
            match spawned {
                Ok(_) => *started = true,
                Err(error) => tracing::warn!(%error, "cannot start the text cursor watcher"),
            }
        }
        *started
    }
}

fn watch_loop(shared: &Shared) {
    let mut eyes = platform::Eyes::new();
    loop {
        let Ok(mut slot) = shared.watch.lock() else {
            return;
        };
        let (stream_id, tap, lively, began) = loop {
            let now = Instant::now();
            let wait = match slot.as_ref() {
                Some(watch) => {
                    let due = watch.due(now);
                    if due <= now {
                        break (watch.stream_id, watch.tap, watch.lively(now), now);
                    }
                    due - now
                }
                None => Duration::from_secs(3600),
            };
            let Ok((next, _)) = shared.wake.wait_timeout(slot, wait) else {
                return;
            };
            slot = next;
        };
        drop(slot);
        let seen = eyes.look(lively);
        let Ok(mut slot) = shared.watch.lock() else {
            return;
        };
        if let Some(watch) = slot.as_mut().filter(|watch| watch.stream_id == stream_id) {
            if let Some(message) = watch.note(&seen, tap, began, Instant::now()) {
                if watch.out.send(message).is_err() {
                    *slot = None;
                }
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::{Area, Seen};
    use std::time::{Duration, Instant};
    use windows::core::Interface;
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, SAFEARRAY,
    };
    use windows::Win32::System::Ole::{
        SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound,
        SafeArrayUnaccessData,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{
        AccessibleObjectFromWindow, CUIAutomation8, IAccessible, IUIAutomation2,
        IUIAutomationTextPattern2, IUIAutomationTextRange, IUIAutomationValuePattern,
        TextUnit_Character, UIA_ComboBoxControlTypeId, UIA_DocumentControlTypeId,
        UIA_EditControlTypeId, UIA_TextPattern2Id, UIA_ValuePatternId,
    };
    use windows::Win32::UI::HiDpi::{
        GetWindowDpiAwarenessContext, SetThreadDpiAwarenessContext,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetCursorInfo, GetGUIThreadInfo, GetSystemMetrics, IsHungAppWindow,
        LoadCursorW, CURSORINFO, GUITHREADINFO, IDC_IBEAM, OBJID_CARET, SM_CXSCREEN, SM_CYSCREEN,
    };

    /// `STATE_SYSTEM_INVISIBLE` of Active Accessibility.
    const STATE_INVISIBLE: i32 = 0x8000;
    /// Longest wait for one UI Automation answer, in milliseconds.
    const UIA_TIMEOUT_MS: u32 = 500;
    /// Pause after a program did not answer UI Automation in time twice.
    const UIA_PAUSE: Duration = Duration::from_secs(10);

    /// A window that did not answer UI Automation in time.
    struct Slow {
        window: isize,
        /// When to ask again; `None` after the first time, because a program
        /// that just wakes up is slow only once.
        until: Option<Instant>,
    }

    /// Reads the text cursor. Lives on its own thread.
    pub struct Eyes {
        automation: Option<IUIAutomation2>,
        /// Window that was too slow the last time.
        slow: Option<Slow>,
    }

    impl Eyes {
        pub fn new() -> Self {
            // SAFETY: both calls only change this thread, which lives as long
            // as the daemon and owns no window.
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                if let Err(error) = CoInitializeEx(None, COINIT_MULTITHREADED).ok() {
                    tracing::warn!(%error, "COM is not available for the text cursor");
                }
            }
            Self {
                automation: None,
                slow: None,
            }
        }

        /// Look at the focused window. `thorough` allows UI Automation.
        pub fn look(&mut self, thorough: bool) -> Seen {
            let screen = screen_size();
            let mut info = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: `info` is a valid structure with its size filled in.
            if unsafe { GetGUIThreadInfo(0, &mut info) }.is_err() {
                return Seen::default();
            }
            let mut seen = Seen {
                text_pointer: text_pointer(),
                ..Default::default()
            };
            if let Some(area) = classic_caret(&info) {
                seen.caret = Some(area);
                return seen;
            }
            let focus = info.hwndFocus;
            // SAFETY: a stale window handle only makes the call return false.
            if focus.is_invalid() || unsafe { IsHungAppWindow(focus) }.as_bool() {
                return seen;
            }
            if let Some(area) = accessible_caret(focus, screen) {
                seen.caret = Some(area);
                return seen;
            }
            let class = class_name(focus);
            if class.starts_with("Chrome_") || class.starts_with("Mozilla") {
                return seen;
            }
            let window = focus.0 as isize;
            let slow_before = self.slow.as_ref().is_some_and(|slow| slow.window == window);
            let paused = slow_before
                && self
                    .slow
                    .as_ref()
                    .and_then(|slow| slow.until)
                    .is_some_and(|until| Instant::now() < until);
            if !thorough || paused {
                seen.unknown = true;
                return seen;
            }
            // Made first: only the program counts for the time below.
            self.automation();
            let started = Instant::now();
            let answer = self.automation_caret(screen);
            if started.elapsed() >= Duration::from_millis(u64::from(UIA_TIMEOUT_MS)) && answer.is_none() {
                self.slow = Some(Slow {
                    window,
                    until: slow_before.then(|| Instant::now() + UIA_PAUSE),
                });
            } else if slow_before {
                self.slow = None;
            }
            if let Some((caret, field)) = answer {
                seen.caret = caret;
                seen.field = field;
            }
            seen
        }

        fn automation(&mut self) -> Option<&IUIAutomation2> {
            if self.automation.is_none() {
                // SAFETY: COM was initialised on this thread; the object stays
                // on it.
                let made = unsafe {
                    CoCreateInstance::<_, IUIAutomation2>(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                        .and_then(|automation| {
                            automation.SetConnectionTimeout(UIA_TIMEOUT_MS)?;
                            automation.SetTransactionTimeout(UIA_TIMEOUT_MS)?;
                            automation.SetAutoSetFocus(false)?;
                            Ok(automation)
                        })
                };
                match made {
                    Ok(automation) => self.automation = Some(automation),
                    Err(error) => tracing::debug!(%error, "UI Automation is not available"),
                }
            }
            self.automation.as_ref()
        }

        /// The cursor and the field of the focused element, when it is an
        /// editable text field.
        fn automation_caret(&mut self, screen: (u32, u32)) -> Option<(Option<Area>, Option<Area>)> {
            let automation = self.automation()?;
            // SAFETY: plain COM calls on live interface pointers.
            unsafe {
                let element = automation.GetFocusedElement().ok()?;
                let kind = element.CurrentControlType().ok()?;
                if kind != UIA_EditControlTypeId
                    && kind != UIA_DocumentControlTypeId
                    && kind != UIA_ComboBoxControlTypeId
                {
                    return None;
                }
                let read_only = element
                    .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .and_then(|value| value.CurrentIsReadOnly())
                    .is_ok_and(|read_only| read_only.as_bool());
                if read_only {
                    return None;
                }
                let field = element
                    .CurrentBoundingRectangle()
                    .ok()
                    .and_then(|rect| from_rect(&rect, screen));
                let caret = element
                    .GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id)
                    .and_then(|pattern| {
                        let mut active = Default::default();
                        pattern.GetCaretRange(&mut active)
                    })
                    .ok()
                    .and_then(|range| range_area(&range, screen));
                Some((caret, field))
            }
        }
    }

    /// Size of the primary screen as this thread sees it now.
    fn screen_size() -> (u32, u32) {
        // SAFETY: GetSystemMetrics only reads system constants.
        let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        (width.max(0) as u32, height.max(0) as u32)
    }

    fn from_rect(rect: &RECT, screen: (u32, u32)) -> Option<Area> {
        Area::from_pixels(
            f64::from(rect.left),
            f64::from(rect.top),
            f64::from(rect.right.saturating_sub(rect.left)),
            f64::from(rect.bottom.saturating_sub(rect.top)),
            screen,
        )
    }

    /// The caret of a classic Win32 text control.
    fn classic_caret(info: &GUITHREADINFO) -> Option<Area> {
        let window = info.hwndCaret;
        let rect = info.rcCaret;
        if window.is_invalid() || rect.bottom <= rect.top {
            return None;
        }
        let mut corners = [
            POINT { x: rect.left, y: rect.top },
            POINT { x: rect.right, y: rect.bottom },
        ];
        // SAFETY: the caret is in the units of its own window. Windows shows an
        // old program a smaller screen, so the place and the size of the screen
        // are both read the way that window sees them. The mode of this thread
        // is put back afterwards.
        let (placed, screen) = unsafe {
            let before = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(window));
            let placed = corners
                .iter_mut()
                .all(|corner| ClientToScreen(window, corner).as_bool());
            let screen = screen_size();
            SetThreadDpiAwarenessContext(before);
            (placed, screen)
        };
        if !placed {
            return None;
        }
        from_rect(
            &RECT {
                left: corners[0].x,
                top: corners[0].y,
                right: corners[1].x,
                bottom: corners[1].y,
            },
            screen,
        )
    }

    /// The caret object that Chromium programs and Office offer.
    fn accessible_caret(window: HWND, screen: (u32, u32)) -> Option<Area> {
        let mut object = std::ptr::null_mut();
        // SAFETY: on success `object` owns one reference to an IAccessible,
        // which `from_raw` takes over. The locations are plain out values.
        unsafe {
            AccessibleObjectFromWindow(
                window,
                OBJID_CARET.0 as u32,
                &IAccessible::IID,
                &mut object,
            )
            .ok()?;
            if object.is_null() {
                return None;
            }
            let caret = IAccessible::from_raw(object);
            let itself = VARIANT::from(0i32);
            let state = caret.get_accState(&itself).ok()?;
            // Chromium keeps the old rectangle after it hides the caret.
            if i32::try_from(&state).ok()? & STATE_INVISIBLE != 0 {
                return None;
            }
            let (mut left, mut top, mut width, mut height) = (0, 0, 0, 0);
            caret
                .accLocation(&mut left, &mut top, &mut width, &mut height, &itself)
                .ok()?;
            Area::from_pixels(
                f64::from(left),
                f64::from(top),
                f64::from(width),
                f64::from(height),
                screen,
            )
        }
    }

    /// The first rectangle of a text range. A cursor is an empty range, so the
    /// character next to it gives the place.
    unsafe fn range_area(range: &IUIAutomationTextRange, screen: (u32, u32)) -> Option<Area> {
        // SAFETY: the caller passes a live range; the clone is ours to change.
        let rect = unsafe {
            first_rect(range).or_else(|| {
                let near = range.Clone().ok()?;
                near.ExpandToEnclosingUnit(TextUnit_Character).ok()?;
                first_rect(&near)
            })
        }?;
        Area::from_pixels(rect[0], rect[1], 0.0, rect[3], screen)
    }

    /// Left, top, width and height of the first line of a range.
    unsafe fn first_rect(range: &IUIAutomationTextRange) -> Option<[f64; 4]> {
        // SAFETY: the array returned by UI Automation holds doubles and is
        // ours to free. It is read only inside its bounds.
        unsafe {
            let array: *mut SAFEARRAY = range.GetBoundingRectangles().ok()?;
            if array.is_null() {
                return None;
            }
            let read = (|| {
                let low = SafeArrayGetLBound(array, 1).ok()?;
                let high = SafeArrayGetUBound(array, 1).ok()?;
                if high.checked_sub(low)? < 3 {
                    return None;
                }
                let mut data = std::ptr::null_mut();
                SafeArrayAccessData(array, &mut data).ok()?;
                let values = std::slice::from_raw_parts(data as *const f64, 4);
                let rect = [values[0], values[1], values[2], values[3]];
                let _ = SafeArrayUnaccessData(array);
                Some(rect)
            })();
            let _ = SafeArrayDestroy(array);
            read
        }
    }

    fn class_name(window: HWND) -> String {
        let mut name = [0u16; 128];
        // SAFETY: the buffer is valid for its length.
        let length = unsafe { GetClassNameW(window, &mut name) };
        String::from_utf16_lossy(&name[..(length.max(0) as usize).min(name.len())])
    }

    /// True when the mouse pointer has the shape for text.
    fn text_pointer() -> bool {
        let mut info = CURSORINFO {
            cbSize: std::mem::size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `info` has its size filled in; the system cursor is shared
        // and must not be freed.
        unsafe {
            GetCursorInfo(&mut info).is_ok()
                && LoadCursorW(None, IDC_IBEAM).is_ok_and(|text| text == info.hCursor)
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::Seen;

    /// There is nothing to look at outside Windows.
    pub struct Eyes;

    impl Eyes {
        pub fn new() -> Self {
            Self
        }

        pub fn look(&mut self, _thorough: bool) -> Seen {
            Seen::default()
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn area(x: f32, y: f32) -> Area {
        Area {
            x,
            y,
            width: 0.0005,
            height: 0.02,
        }
    }

    fn caret(x: f32, y: f32) -> Seen {
        Seen {
            caret: Some(area(x, y)),
            ..Default::default()
        }
    }

    fn tap(id: u32, x: f32, y: f32, at: Instant) -> Tap {
        Tap { id, x, y, at, step: 0, before: None }
    }

    fn watch() -> Watch {
        Watch::new(7, tokio::sync::mpsc::unbounded_channel().0)
    }

    #[test]
    fn pixels_become_parts_of_the_screen() {
        let caret = Area::from_pixels(960.0, 540.0, 1.0, 27.0, (1920, 1080)).unwrap();
        assert_eq!((caret.x, caret.y), (0.5, 0.5));
        assert!((caret.height - 0.025).abs() < 1e-6);
        // Second monitor, scrolled away, no height, no screen.
        assert!(Area::from_pixels(2500.0, 540.0, 1.0, 27.0, (1920, 1080)).is_none());
        assert!(Area::from_pixels(960.0, -400.0, 1.0, 27.0, (1920, 1080)).is_none());
        assert!(Area::from_pixels(960.0, 540.0, 1.0, 0.0, (1920, 1080)).is_none());
        assert!(Area::from_pixels(f64::NAN, 540.0, 1.0, 27.0, (1920, 1080)).is_none());
        assert!(Area::from_pixels(1.0, 1.0, 1.0, 27.0, (0, 0)).is_none());
    }

    #[test]
    fn only_a_click_on_text_counts() {
        let now = Instant::now();
        // The chat box at the bottom keeps the focus; the click was on top.
        assert!(tapped_text(&caret(0.5, 0.95), &tap(1, 0.5, 0.1, now)).is_none());
        // Close to the cursor.
        assert!(tapped_text(&caret(0.5, 0.95), &tap(1, 0.52, 0.96, now)).is_some());
        // Far away along the same long field, with the text pointer.
        let long = Seen {
            text_pointer: true,
            ..caret(0.1, 0.05)
        };
        assert_eq!(tapped_text(&long, &tap(1, 0.8, 0.06, now)), long.caret);
        // The address bar of Chrome: no text pointer, cursor at the start.
        let bar = caret(0.11, 0.06);
        assert_eq!(tapped_text(&bar, &tap(1, 0.4, 0.073, now)), bar.caret);
        // A button beside the box that has the cursor already.
        let send = Tap {
            before: bar.caret,
            ..tap(1, 0.4, 0.073, now)
        };
        assert!(tapped_text(&bar, &send).is_none());
        // "Send" empties the box, so its cursor goes back to the start.
        let sent = Tap {
            before: caret(0.6, 0.95).caret,
            ..tap(1, 0.95, 0.95, now)
        };
        assert!(tapped_text(&caret(0.3, 0.95), &sent).is_none());
        // From a text on the page to the address bar.
        let moved = Tap {
            before: caret(0.3, 0.5).caret,
            ..tap(1, 0.4, 0.073, now)
        };
        assert_eq!(tapped_text(&bar, &moved), bar.caret);
        // No cursor at all, even with the text pointer: text that is only read.
        let reading = Seen {
            text_pointer: true,
            ..Default::default()
        };
        assert!(tapped_text(&reading, &tap(1, 0.5, 0.5, now)).is_none());
        // Only the field is known: the place of the click is used.
        let field = Seen {
            field: Some(Area {
                x: 0.3,
                y: 0.9,
                width: 0.2,
                height: 0.05,
            }),
            ..Default::default()
        };
        assert_eq!(tapped_text(&field, &tap(1, 0.4, 0.92, now)).unwrap().x, 0.4);
        assert!(tapped_text(&field, &tap(1, 0.6, 0.92, now)).is_none());
    }

    #[test]
    fn a_click_reports_even_when_the_cursor_did_not_move() {
        let mut watch = watch();
        let start = Instant::now();
        assert!(watch.note(&caret(0.5, 0.5), None, start, start).unwrap().visible);
        assert!(watch.note(&caret(0.5, 0.5), None, start, start).is_none());
        watch.tap = Some(tap(9, 0.5, 0.51, start));
        let at = start + TAP_SAMPLES[0];
        let message = watch.note(&caret(0.5, 0.5), watch.tap, at, at).unwrap();
        assert_eq!((message.tap, message.stream_id), (9, 7));
        assert!(watch.tap.is_none());
    }

    #[test]
    fn a_click_is_given_up_after_the_last_look() {
        let mut watch = watch();
        let start = Instant::now();
        watch.active_at = Some(start);
        watch.tap = Some(tap(3, 0.1, 0.1, start));
        for (index, wait) in TAP_SAMPLES.iter().enumerate() {
            watch.looked_at = Some(start + *wait - Duration::from_millis(1));
            assert_eq!(watch.due(start + *wait), start + *wait, "look {index}");
            let message = watch.note(&Seen::default(), watch.tap, start + *wait, start + *wait);
            assert!(message.is_none_or(|message| message.tap == 0));
        }
        assert!(watch.tap.is_none());
    }

    #[test]
    fn a_newer_click_waits_for_its_own_look() {
        let mut watch = watch();
        let start = Instant::now();
        let old = tap(1, 0.5, 0.5, start);
        watch.tap = Some(tap(2, 0.5, 0.5, start));
        let at = start + TAP_SAMPLES[0];
        let message = watch.note(&caret(0.5, 0.5), Some(old), at, at).unwrap();
        assert_eq!(message.tap, 0);
        assert_eq!(watch.tap.unwrap().id, 2);
    }

    #[test]
    fn a_look_right_after_the_click_does_not_judge_it() {
        // The cursor and the pointer are still those of the text box that had
        // the focus; the click was on a button.
        let mut watch = watch();
        let start = Instant::now();
        let stale = Seen {
            text_pointer: true,
            ..caret(0.2, 0.05)
        };
        watch.tap = Some(tap(4, 0.8, 0.6, start));
        let soon = start + Duration::from_millis(1);
        assert_eq!(watch.note(&stale, watch.tap, soon, soon).unwrap().tap, 0);
        assert_eq!(watch.tap.unwrap().step, 0);
        let at = start + TAP_SAMPLES[0];
        assert!(watch.note(&caret(0.2, 0.05), watch.tap, at, at).is_none());
        assert_eq!(watch.tap.unwrap().step, 1);
    }

    #[test]
    fn a_slow_first_look_leaves_another_one() {
        let mut watch = watch();
        let start = Instant::now();
        watch.tap = Some(tap(5, 0.5, 0.5, start));
        let began = start + TAP_SAMPLES[0];
        let ended = start + Duration::from_millis(1100);
        watch.note(&Seen::default(), watch.tap, began, ended);
        assert!(watch.due(ended) <= ended);
        let message = watch.note(&caret(0.5, 0.5), watch.tap, ended, ended).unwrap();
        assert_eq!(message.tap, 5);
    }

    #[test]
    fn typing_makes_the_looks_frequent() {
        let mut watch = watch();
        let start = Instant::now();
        assert_eq!(watch.due(start), start);
        watch.looked_at = Some(start);
        assert_eq!(watch.due(start), start + IDLE_POLL);
        watch.active_at = Some(start);
        assert_eq!(watch.due(start), start + LIVELY_POLL);
        assert_eq!(watch.due(start + LIVELY_FOR), start + IDLE_POLL);
    }

    #[test]
    fn reports_moves_and_the_end_of_typing_but_no_noise() {
        let mut watch = watch();
        let now = Instant::now();
        assert!(!watch.note(&Seen::default(), None, now, now).unwrap().visible);
        assert!(watch.note(&Seen::default(), None, now, now).is_none());
        assert!(watch.note(&caret(0.2, 0.2), None, now, now).unwrap().visible);
        assert!(watch.note(&caret(0.2004, 0.2), None, now, now).is_none());
        assert!(watch.note(&caret(0.25, 0.2), None, now, now).is_some());
        let unknown = Seen {
            unknown: true,
            ..Default::default()
        };
        assert!(watch.note(&unknown, None, now, now).is_none());
        assert!(!watch.note(&Seen::default(), None, now, now).unwrap().visible);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opens a small window on an interactive desktop"]
    fn finds_the_caret_of_a_real_text_box() {
        use windows::core::w;
        use windows::Win32::Foundation::{HWND, POINT};
        use windows::Win32::UI::HiDpi::{
            SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            DPI_AWARENESS_CONTEXT_UNAWARE,
        };
        use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, GetForegroundWindow, PeekMessageW, SetForegroundWindow,
            TranslateMessage, MSG, PM_REMOVE, WINDOW_EX_STYLE, WINDOW_STYLE, WS_BORDER, WS_CHILD,
            WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
        };

        /// Pump messages of the test window while another thread looks.
        fn look_from_outside() -> Seen {
            let looker = std::thread::spawn(|| platform::Eyes::new().look(true));
            let mut message = MSG::default();
            while !looker.is_finished() {
                // SAFETY: a standard message loop on the thread of the window.
                unsafe {
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            looker.join().unwrap()
        }

        fn found(context: DPI_AWARENESS_CONTEXT) -> Area {
            // SAFETY: the windows belong to this thread and are destroyed here.
            unsafe {
                let before = SetThreadDpiAwarenessContext(context);
                let window = CreateWindowExW(
                    WS_EX_TOPMOST,
                    w!("STATIC"),
                    w!("caret test"),
                    WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                    300,
                    200,
                    500,
                    200,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                let edit: HWND = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("EDIT"),
                    w!("hello"),
                    WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(0),
                    40,
                    30,
                    300,
                    30,
                    Some(window),
                    None,
                    None,
                    None,
                )
                .unwrap();
                let _ = SetFocus(Some(edit));
                let mut seen = Seen::default();
                for _ in 0..20 {
                    let _ = SetForegroundWindow(window);
                    seen = look_from_outside();
                    if seen.caret.is_some() {
                        break;
                    }
                }
                let in_front = GetForegroundWindow() == window;
                let mut corner = POINT { x: 0, y: 0 };
                let _ = windows::Win32::Graphics::Gdi::ClientToScreen(edit, &mut corner);
                let width = windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                    windows::Win32::UI::WindowsAndMessaging::SM_CXSCREEN,
                );
                let expected = corner.x as f32 / width as f32;
                DestroyWindow(window).unwrap();
                SetThreadDpiAwarenessContext(before);
                assert!(in_front, "Windows kept another window in front; run the test again");
                let caret = seen.caret.expect("the text box has a caret");
                assert!(
                    (caret.x - expected).abs() < 0.01,
                    "caret at {} instead of {expected}",
                    caret.x
                );
                caret
            }
        }

        let sharp = found(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let scaled = found(DPI_AWARENESS_CONTEXT_UNAWARE);
        assert!(sharp.height > 0.0 && scaled.height > 0.0);
    }
}
