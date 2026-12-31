use std::ops::Range;

use gpui::{
    actions, div, fill, point, prelude::*, px, relative, size, App, Bounds, ClipboardItem, Context,
    CursorStyle, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Render, ShapedLine, SharedString,
    Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window,
};
use tacet_ui::{StyledRadiusExt, TypographyTokens};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::StudioTheme;

/// Horizontal breathing inset inside `InlineTextElement` so the 1.5px caret at index 0 never
/// overlaps the first character or placeholder glyph.
const TEXT_INSET_X: f32 = 2.5;

actions!(
    inline_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        NextMeasure,
        PrevMeasure,
        UpItem,
        DownItem,
        DismissRibbon,
        CommitInput,
        ShiftCommitInput,
        AuditionPlayback,
    ]
);

/// Events emitted by `InlineTextInput` to `TacetStudio`.
#[derive(Debug, Clone)]
pub enum InlineInputEvent {
    TextEdited { text: String, cursor_byte: usize },
    CursorMoved { cursor_byte: usize },
    RequestNextMeasure,
    RequestPrevMeasure,
    RequestUp,
    RequestDown,
    RequestStepPrevMeasureTail,
    RequestStepNextMeasureHead,
    RequestTogglePlayback,
    RequestDismiss,
    RequestCommit,
    RequestShiftCommit,
}

/// Registers keybindings for the `InlineMeasureInput` context.
pub fn bind_inline_input_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some("InlineMeasureInput")),
        KeyBinding::new("delete", Delete, Some("InlineMeasureInput")),
        KeyBinding::new("left", Left, Some("InlineMeasureInput")),
        KeyBinding::new("right", Right, Some("InlineMeasureInput")),
        KeyBinding::new("shift-left", SelectLeft, Some("InlineMeasureInput")),
        KeyBinding::new("shift-right", SelectRight, Some("InlineMeasureInput")),
        KeyBinding::new("cmd-a", SelectAll, Some("InlineMeasureInput")),
        KeyBinding::new("cmd-v", Paste, Some("InlineMeasureInput")),
        KeyBinding::new("cmd-c", Copy, Some("InlineMeasureInput")),
        KeyBinding::new("cmd-x", Cut, Some("InlineMeasureInput")),
        KeyBinding::new("home", Home, Some("InlineMeasureInput")),
        KeyBinding::new("end", End, Some("InlineMeasureInput")),
        KeyBinding::new("tab", NextMeasure, Some("InlineMeasureInput")),
        KeyBinding::new("shift-tab", PrevMeasure, Some("InlineMeasureInput")),
        KeyBinding::new("up", UpItem, Some("InlineMeasureInput")),
        KeyBinding::new("down", DownItem, Some("InlineMeasureInput")),
        KeyBinding::new("escape", DismissRibbon, Some("InlineMeasureInput")),
        KeyBinding::new("enter", CommitInput, Some("InlineMeasureInput")),
        KeyBinding::new("shift-enter", ShiftCommitInput, Some("InlineMeasureInput")),
        KeyBinding::new("shift-space", AuditionPlayback, Some("InlineMeasureInput")),
    ]);
}

/// Native GPUI IME-capable inline text editor embedded inside the Zero-Layout-Shift measure ribbon
/// and the inline score metadata editor.
pub struct InlineTextInput {
    pub focus_handle: FocusHandle,
    pub content: SharedString,
    pub placeholder: SharedString,
    pub selected_range: Range<usize>,
    pub selection_reversed: bool,
    pub marked_range: Option<Range<usize>>,
    pub theme: StudioTheme,
    pub pipe_advances_measure: bool,
    pub monospace: bool,
    pub frameless: bool,
    pub font_size_px: f32,
    scroll_offset_x: Pixels,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
}

impl EventEmitter<InlineInputEvent> for InlineTextInput {}

impl InlineTextInput {
    pub fn new(cx: &mut Context<Self>, theme: StudioTheme) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: SharedString::default(),
            placeholder: SharedString::default(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            theme,
            pipe_advances_measure: true,
            monospace: true,
            frameless: false,
            font_size_px: 14.0,
            scroll_offset_x: px(0.0),
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
        }
    }

    /// Creates a general-purpose single-line text input (e.g. for score title / composer)
    /// using the system UI font and accepting literal `|` characters.
    pub fn new_plain(
        cx: &mut Context<Self>,
        theme: StudioTheme,
        placeholder: impl Into<SharedString>,
    ) -> Self {
        let mut inp = Self::new(cx, theme);
        inp.pipe_advances_measure = false;
        inp.monospace = false;
        inp.font_size_px = 13.5;
        inp.placeholder = placeholder.into();
        inp
    }

    pub fn set_placeholder(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = text.into();
        cx.notify();
    }

    /// Programmatically sets the buffer (e.g., on measure projection or downstream compensation)
    /// without firing a recursive `TextEdited` event.
    pub fn set_text_and_cursor(
        &mut self,
        text: String,
        cursor_byte: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let clamped = clamp_char_boundary(&text, cursor_byte);
        self.set_text_and_selection(text, clamped..clamped, window, cx);
    }

    /// Programmatically sets the buffer and highlights `selection` (clamped to UTF-8 boundaries)
    /// without firing a recursive `TextEdited` event.
    pub fn set_text_and_selection(
        &mut self,
        text: String,
        selection: Range<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let start = clamp_char_boundary(&text, selection.start);
        let end = clamp_char_boundary(&text, selection.end).max(start);
        self.content = text.into();
        self.selected_range = start..end;
        self.selection_reversed = false;
        self.marked_range = None;
        if let Some(b) = self.last_bounds {
            self.sync_layout_and_scroll(b.size.width, window);
        }
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    /// Synchronously shapes `self.content` and updates horizontal scroll so `bounds_for_range`
    /// (macOS IME candidate popup) and cursor tracking are always exact even before the next paint.
    pub(crate) fn sync_layout_and_scroll(&mut self, width: Pixels, window: &Window) {
        let colors = self.theme.tokens().colors;
        let content_empty = self.content.is_empty();
        let (display_text, text_color) = if content_empty {
            (self.placeholder.clone(), colors.text.subtle)
        } else {
            (self.content.clone(), colors.text.primary)
        };
        let mut font = window.text_style().font();
        if self.monospace && self.content.is_ascii() {
            font.family = TypographyTokens::FONT_MONO.into();
        }
        let run = TextRun {
            len: display_text.len(),
            font,
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(
            display_text.clone(),
            px(self.font_size_px),
            &[run],
            None,
        );
        let safe_cursor = if content_empty {
            0
        } else {
            clamp_char_boundary(&display_text, self.cursor_offset())
        };
        let cursor_pos = line.x_for_index(safe_cursor);
        let avail_w = (width - px(TEXT_INSET_X + 4.0)).max(px(24.0));
        let max_scroll = (line.width - avail_w + px(8.0)).max(px(0.0));
        let mut scroll_x = self.scroll_offset_x.clamp(px(0.0), max_scroll);
        let pad = px(6.0);
        if cursor_pos - scroll_x > avail_w - pad {
            scroll_x = (cursor_pos - (avail_w - pad)).clamp(px(0.0), max_scroll);
        } else if cursor_pos < scroll_x + pad {
            scroll_x = (cursor_pos - pad).max(px(0.0));
        }
        self.scroll_offset_x = scroll_x;
        self.last_layout = Some(line);
    }

    pub fn cursor_offset(&self) -> usize {
        let sel = self.safe_byte_range(&self.selected_range);
        if self.selection_reversed {
            sel.start
        } else {
            sel.end
        }
    }

    pub(crate) fn last_bounds(&self) -> Option<Bounds<Pixels>> {
        self.last_bounds
    }

    pub(crate) fn scroll_offset_x(&self) -> Pixels {
        self.scroll_offset_x
    }

    pub(crate) fn has_layout(&self) -> bool {
        self.last_layout.is_some()
    }

    pub fn utf16_len(&self) -> usize {
        self.content.encode_utf16().count()
    }

    pub fn safe_byte_range(&self, r: &Range<usize>) -> Range<usize> {
        safe_byte_range_str(&self.content, r)
    }

    pub fn safe_byte_range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        safe_byte_range_from_utf16_str(&self.content, range_utf16)
    }

    fn emit_cursor(&self, cx: &mut Context<Self>) {
        cx.emit(InlineInputEvent::CursorMoved {
            cursor_byte: self.cursor_offset(),
        });
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let cur = self.cursor_offset();
            if self.pipe_advances_measure && cur == 0 {
                cx.emit(InlineInputEvent::RequestStepPrevMeasureTail);
                return;
            }
            self.move_to(self.previous_boundary(cur), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx);
        }
        self.emit_cursor(cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            if self.pipe_advances_measure && self.selected_range.end == self.content.len() {
                cx.emit(InlineInputEvent::RequestStepNextMeasureHead);
                return;
            }
            self.move_to(self.next_boundary(self.selected_range.end), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx);
        }
        self.emit_cursor(cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
        self.emit_cursor(cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
        self.emit_cursor(cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx);
        self.emit_cursor(cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.emit_cursor(cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), window, cx);
        self.emit_cursor(cx);
    }

    fn next_measure(&mut self, _: &NextMeasure, _window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(InlineInputEvent::RequestNextMeasure);
    }

    fn prev_measure(&mut self, _: &PrevMeasure, _window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(InlineInputEvent::RequestPrevMeasure);
    }

    fn up_item(&mut self, _: &UpItem, _window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(InlineInputEvent::RequestUp);
    }

    fn down_item(&mut self, _: &DownItem, _window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(InlineInputEvent::RequestDown);
    }

    fn dismiss(&mut self, _: &DismissRibbon, _window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(InlineInputEvent::RequestDismiss);
    }

    fn commit(&mut self, _: &CommitInput, _window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(InlineInputEvent::RequestCommit);
    }

    fn shift_commit(&mut self, _: &ShiftCommitInput, _window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(InlineInputEvent::RequestShiftCommit);
    }

    fn audition_playback(
        &mut self,
        _: &AuditionPlayback,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pipe_advances_measure {
            cx.emit(InlineInputEvent::RequestTogglePlayback);
        }
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let cur = self.cursor_offset();
            if self.pipe_advances_measure && cur == 0 && self.content.is_empty() {
                cx.emit(InlineInputEvent::RequestStepPrevMeasureTail);
                return;
            }
            let prev = self.previous_boundary(cur);
            if cur == prev {
                return;
            }
            self.select_to(prev, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if self.cursor_offset() == next {
                return;
            }
            self.select_to(next, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace('\n', " "), window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let sel = self.safe_byte_range(&self.selected_range);
        if !sel.is_empty() {
            if let Some(slice) = self.content.get(sel) {
                cx.write_to_clipboard(ClipboardItem::new_string(slice.to_string()));
            }
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let sel = self.safe_byte_range(&self.selected_range);
        if !sel.is_empty() {
            if let Some(slice) = self.content.get(sel) {
                cx.write_to_clipboard(ClipboardItem::new_string(slice.to_string()));
            }
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_selecting = true;
        window.focus(&self.focus_handle, cx);
        let idx = self.index_for_mouse_position(event.position);
        if event.modifiers.shift {
            self.select_to(idx, window, cx);
        } else {
            self.move_to(idx, window, cx);
        }
        self.emit_cursor(cx);
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
            self.emit_cursor(cx);
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        let clamped = clamp_char_boundary(&self.content, offset);
        self.selected_range = clamped..clamped;
        self.selection_reversed = false;
        if let Some(b) = self.last_bounds {
            self.sync_layout_and_scroll(b.size.width, window);
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        let clamped = clamp_char_boundary(&self.content, offset);
        if self.selection_reversed {
            self.selected_range.start = clamped;
        } else {
            self.selected_range.end = clamped;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        if let Some(b) = self.last_bounds {
            self.sync_layout_and_scroll(b.size.width, window);
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        line.closest_index_for_x(position.x - bounds.left() + self.scroll_offset_x)
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        offset_to_utf16_str(&self.content, offset)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let safe = self.safe_byte_range(range);
        self.offset_to_utf16(safe.start)..self.offset_to_utf16(safe.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }
}

fn offset_from_utf16_str(content: &str, offset: usize) -> usize {
    let mut utf8 = 0;
    let mut utf16 = 0;
    for ch in content.chars() {
        if utf16 >= offset {
            break;
        }
        utf16 += ch.len_utf16();
        utf8 += ch.len_utf8();
    }
    utf8
}

fn offset_to_utf16_str(content: &str, offset: usize) -> usize {
    let clamped = clamp_char_boundary(content, offset);
    let mut utf16 = 0;
    let mut utf8 = 0;
    for ch in content.chars() {
        if utf8 >= clamped {
            break;
        }
        utf8 += ch.len_utf8();
        utf16 += ch.len_utf16();
    }
    utf16
}

fn safe_byte_range_str(content: &str, r: &Range<usize>) -> Range<usize> {
    let start = clamp_char_boundary(content, r.start);
    let end = clamp_char_boundary(content, r.end).max(start);
    start..end
}

fn safe_byte_range_from_utf16_str(content: &str, range_utf16: &Range<usize>) -> Range<usize> {
    let total_u16 = content.encode_utf16().count();
    let start_u16 = range_utf16.start.min(total_u16);
    let end_u16 = if range_utf16.end < range_utf16.start {
        // Guard against `NSRange { location, length }` wraparound in upstream platform backends.
        total_u16
    } else {
        range_utf16.end.min(total_u16)
    };
    let start_b = clamp_char_boundary(content, offset_from_utf16_str(content, start_u16));
    let end_b = clamp_char_boundary(content, offset_from_utf16_str(content, end_u16)).max(start_b);
    start_b..end_b
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

impl EntityInputHandler for InlineTextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let total_u16 = self.utf16_len();
        if range_utf16.start >= total_u16 {
            return None;
        }
        let range = self.safe_byte_range_from_utf16(&range_utf16);
        // Leave `actual_range` untouched (`None`) so `gpui_platform_macos 0.3.0`'s unchecked
        // `actual_range.write(...)` can never dereference a NULL pointer passed by AppKit/AutoFill.
        self.content.get(range).map(str::to_owned)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.safe_byte_range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
        self.emit_cursor(cx);
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.utf16_len())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Typing `|` acts as an intuitive barline shortcut advancing smoothly to the next measure!
        if self.pipe_advances_measure && new_text == "|" && range_utf16.is_none() {
            cx.emit(InlineInputEvent::RequestNextMeasure);
            return;
        }

        let range = range_utf16
            .as_ref()
            .map(|r| self.safe_byte_range_from_utf16(r))
            .or_else(|| self.marked_range.as_ref().map(|r| self.safe_byte_range(r)))
            .unwrap_or_else(|| self.safe_byte_range(&self.selected_range));

        let prefix = self.content.get(0..range.start).unwrap_or("");
        let suffix = self.content.get(range.end..).unwrap_or("");
        let updated = format!("{prefix}{new_text}{suffix}");
        let new_cursor = range.start + new_text.len();
        self.content = updated.clone().into();
        self.selected_range = new_cursor..new_cursor;
        self.selection_reversed = false;
        self.marked_range.take();
        if let Some(b) = self.last_bounds {
            self.sync_layout_and_scroll(b.size.width, window);
        }
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();

        cx.emit(InlineInputEvent::TextEdited {
            text: updated,
            cursor_byte: new_cursor,
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.safe_byte_range_from_utf16(r))
            .or_else(|| self.marked_range.as_ref().map(|r| self.safe_byte_range(r)))
            .unwrap_or_else(|| self.safe_byte_range(&self.selected_range));

        let prefix = self.content.get(0..range.start).unwrap_or("");
        let suffix = self.content.get(range.end..).unwrap_or("");
        let updated = format!("{prefix}{new_text}{suffix}");
        let ins_start_utf16 = offset_to_utf16_str(&updated, range.start);
        let ins_len_utf16 = new_text.encode_utf16().count();
        self.content = updated.into();
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            self.marked_range = None;
        }
        self.selected_range = new_selected_range_utf16
            .map(|sel| {
                let s0 = sel.start.min(ins_len_utf16);
                let s1 = if sel.end < sel.start {
                    ins_len_utf16
                } else {
                    sel.end.min(ins_len_utf16).max(s0)
                };
                self.safe_byte_range_from_utf16(&(ins_start_utf16 + s0..ins_start_utf16 + s1))
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;
        if let Some(b) = self.last_bounds {
            self.sync_layout_and_scroll(b.size.width, window);
        }
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.last_bounds.is_none() {
            self.last_bounds = Some(bounds);
        }
        if self.content.is_empty() {
            return Some(Bounds::from_corners(
                point(bounds.left(), bounds.top()),
                point(bounds.left() + px(1.0), bounds.bottom()),
            ));
        }
        if self
            .last_layout
            .as_ref()
            .map(|l| l.text != self.content)
            .unwrap_or(true)
        {
            self.sync_layout_and_scroll(bounds.size.width, window);
        }
        let Some(last_layout) = self.last_layout.as_ref() else {
            return Some(Bounds::from_corners(
                point(bounds.left(), bounds.top()),
                point(bounds.left() + px(1.0), bounds.bottom()),
            ));
        };
        let range = self.safe_byte_range_from_utf16(&range_utf16);
        let sx = self.scroll_offset_x;
        let text_left = bounds.left() + px(TEXT_INSET_X);
        let x0 = (text_left + last_layout.x_for_index(range.start) - sx)
            .clamp(bounds.left(), bounds.right());
        let x1 = (text_left + last_layout.x_for_index(range.end) - sx)
            .clamp(bounds.left(), bounds.right())
            .max(x0);
        Some(Bounds::from_corners(
            point(x0, bounds.top()),
            point(x1, bounds.bottom()),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.last_bounds?;
        if !self.content.is_empty()
            && self
                .last_layout
                .as_ref()
                .map(|l| l.text != self.content)
                .unwrap_or(true)
        {
            self.sync_layout_and_scroll(bounds.size.width, window);
        }
        let line_point = bounds.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;
        let rel_x = (line_point.x - px(TEXT_INSET_X)).max(px(0.0));
        let utf8 = last_layout.closest_index_for_x(rel_x + self.scroll_offset_x);
        Some(self.offset_to_utf16(utf8))
    }
}

struct InlineTextElement {
    input: Entity<InlineTextInput>,
}

struct InlinePrepaint {
    line: Option<ShapedLine>,
    scroll_x: Pixels,
    text_x: Pixels,
    text_y: Pixels,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl Element for InlineTextElement {
    type RequestLayoutState = ();
    type PrepaintState = InlinePrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let colors = input.theme.tokens().colors;
        let content = input.content.clone();
        let content_empty = content.is_empty();
        let selected_range = input.safe_byte_range(&input.selected_range);
        let cursor_idx = input.cursor_offset();
        let prev_scroll = input.scroll_offset_x;
        let use_mono = input.monospace && content.is_ascii();
        let style = window.text_style();

        let (display_text, text_color) = if content_empty {
            (input.placeholder.clone(), colors.text.subtle)
        } else {
            (content, colors.text.primary)
        };

        let mut font = style.font();
        if use_mono {
            font.family = TypographyTokens::FONT_MONO.into();
        }
        let run = TextRun {
            len: display_text.len(),
            font,
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs: Vec<TextRun> = if !content_empty {
            if let Some(marked) = input.marked_range.as_ref() {
                let m_start = clamp_char_boundary(&display_text, marked.start);
                let m_end = clamp_char_boundary(&display_text, marked.end).max(m_start);
                let tail_len = display_text.len().saturating_sub(m_end);
                vec![
                    TextRun {
                        len: m_start,
                        ..run.clone()
                    },
                    TextRun {
                        len: m_end - m_start,
                        underline: Some(UnderlineStyle {
                            color: Some(colors.text.accent),
                            thickness: px(1.5),
                            wavy: false,
                        }),
                        ..run.clone()
                    },
                    TextRun {
                        len: tail_len,
                        ..run
                    },
                ]
                .into_iter()
                .filter(|r| r.len > 0)
                .collect()
            } else {
                vec![run]
            }
        } else {
            vec![run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text.clone(), font_size, &runs, None);

        let safe_cursor = if content_empty {
            0
        } else {
            clamp_char_boundary(&display_text, cursor_idx)
        };
        let cursor_pos = line.x_for_index(safe_cursor);
        let avail_w = (bounds.size.width - px(TEXT_INSET_X + 4.0)).max(px(24.0));
        let max_scroll = (line.width - avail_w + px(8.0)).max(px(0.0));
        let mut scroll_x = prev_scroll.clamp(px(0.0), max_scroll);
        let pad = px(6.0);
        if cursor_pos - scroll_x > avail_w - pad {
            scroll_x = (cursor_pos - (avail_w - pad)).clamp(px(0.0), max_scroll);
        } else if cursor_pos < scroll_x + pad {
            scroll_x = (cursor_pos - pad).max(px(0.0));
        }

        // Let `ShapedLine::paint(..., bounds.size.height)` perform the single vertical half-leading
        // centering so glyphs and caret share identical optical vertical alignment.
        let text_x = bounds.left()
            + px(if content_empty {
                TEXT_INSET_X + 1.5
            } else {
                TEXT_INSET_X
            });
        let text_y = bounds.top();
        let glyph_h = (line.ascent + line.descent).clamp(px(12.0), bounds.size.height);
        let glyph_top = bounds.top() + (bounds.size.height - glyph_h) * 0.5;

        let (selection, cursor) = if content_empty || selected_range.is_empty() {
            let cx_px = if content_empty || safe_cursor == 0 {
                bounds.left() + px(0.5)
            } else {
                (text_x + cursor_pos - scroll_x - px(0.75))
                    .clamp(bounds.left(), (bounds.right() - px(1.5)).max(bounds.left()))
            };
            (
                None,
                Some(fill(
                    Bounds::new(point(cx_px, glyph_top), size(px(1.5), glyph_h)),
                    colors.text.accent,
                )),
            )
        } else {
            let s_start = clamp_char_boundary(&display_text, selected_range.start);
            let s_end = clamp_char_boundary(&display_text, selected_range.end).max(s_start);
            let sx0 = (text_x + line.x_for_index(s_start) - scroll_x)
                .clamp(bounds.left(), bounds.right());
            let sx1 = (text_x + line.x_for_index(s_end) - scroll_x)
                .clamp(bounds.left(), bounds.right())
                .max(sx0);
            let sel_color = if input.focus_handle.is_focused(window) {
                colors.score.note_halo_bg
            } else {
                colors.interactive.selected_bg
            };
            (
                Some(fill(
                    Bounds::from_corners(point(sx0, glyph_top), point(sx1, glyph_top + glyph_h)),
                    sel_color,
                )),
                None,
            )
        };

        InlinePrepaint {
            line: Some(line),
            scroll_x,
            text_x,
            text_y,
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        let scroll_x = prepaint.scroll_x;
        let text_x = prepaint.text_x;
        let text_y = prepaint.text_y;
        let Some(line) = prepaint.line.take() else {
            return;
        };
        if let Some(sel) = prepaint.selection.take() {
            window.paint_quad(sel);
        }
        let _ = line.paint(
            point(text_x - scroll_x, text_y),
            bounds.size.height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
        if focus_handle.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        }
        self.input.update(cx, |input, _| {
            input.scroll_offset_x = scroll_x;
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
        });
    }
}

impl Render for InlineTextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.theme.tokens().colors;
        let is_focused = self.focus_handle.is_focused(window);
        let line_h = (self.font_size_px + 7.0).round();
        let base = div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .key_context("InlineMeasureInput")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::next_measure))
            .on_action(cx.listener(Self::prev_measure))
            .on_action(cx.listener(Self::up_item))
            .on_action(cx.listener(Self::down_item))
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(Self::commit))
            .on_action(cx.listener(Self::shift_commit))
            .on_action(cx.listener(Self::audition_playback))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .text_size(px(self.font_size_px))
            .line_height(px(line_h));

        if self.frameless {
            base.px_1()
                .py_0p5()
                .child(InlineTextElement { input: cx.entity() })
        } else {
            base.px_2p5()
                .py_1()
                .radius_sm()
                .bg(colors.surface.input_bg)
                .border_1()
                .border_color(if is_focused {
                    colors.border.focus
                } else {
                    colors.border.default
                })
                .child(InlineTextElement { input: cx.entity() })
        }
    }
}

impl Focusable for InlineTextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::reversed_empty_ranges)]
    fn safe_utf16_ranges_handle_wraparound_oob_and_multibyte_ime_text() {
        let ascii = "r4 e4/4( f# g)";
        // Simulated wrapped NSRange (location=14, length=usize::MAX -> end=13 < start=14)
        let wrapped = safe_byte_range_from_utf16_str(ascii, &(14..13));
        assert_eq!(wrapped, 14..14);
        assert_eq!(ascii.get(wrapped), Some(""));

        let wrapped_mid = safe_byte_range_from_utf16_str(ascii, &(5..0));
        assert_eq!(wrapped_mid, 5..14);
        assert_eq!(ascii.get(wrapped_mid), Some("/4( f# g)"));

        let huge_oob = safe_byte_range_from_utf16_str(ascii, &(0..9999));
        assert_eq!(huge_oob, 0..14);
        assert_eq!(ascii.get(huge_oob), Some(ascii));

        let past_end = safe_byte_range_from_utf16_str(ascii, &(500..600));
        assert_eq!(past_end, 14..14);

        let empty = "";
        assert_eq!(safe_byte_range_from_utf16_str(empty, &(0..100)), 0..0);
        assert_eq!(
            safe_byte_range_from_utf16_str(empty, &(usize::MAX..0)),
            0..0
        );

        let mixed = "r4 中文，【Am7】 🎵 e4/4";
        // Surrogate-pair emoji (2 UTF-16 units) + CJK chars: slicing at every UTF-16 offset must stay valid UTF-8!
        let total_u16 = mixed.encode_utf16().count();
        for start in 0..=total_u16 + 2 {
            for end in [0, start.saturating_sub(1), start, start + 1, total_u16 + 5] {
                let br = safe_byte_range_from_utf16_str(mixed, &(start..end));
                assert!(br.start <= br.end && br.end <= mixed.len());
                assert!(mixed.is_char_boundary(br.start));
                assert!(mixed.is_char_boundary(br.end));
                assert!(mixed.get(br).is_some());
            }
        }
    }
}
