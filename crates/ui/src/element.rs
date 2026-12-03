use crate::{editor::Editor, theme};
use gpui::{
    App, Bounds, ContentMask, Element, ElementId, ElementInputHandler, Entity, GlobalElementId,
    Hsla, InspectorElementId, IntoElement, LayoutId, PaintQuad, Pixels, ShapedLine, SharedString,
    Font, Style, TextRun, UnderlineStyle, Window, fill, point, px, relative, size,
};
use std::ops::Range;
use text::DisplayLine;

const PADDING: Pixels = px(16.);
const CURSOR_WIDTH: Pixels = px(2.);

pub(crate) struct Row {
    /// Offset du début de ligne dans le document.
    pub start: usize,
    pub y: Pixels,
    pub display: DisplayLine,
    pub shaped: ShapedLine,
    number: ShapedLine,
}

/// Lignes visibles au dernier dessin, pour situer la souris et l'IME.
pub(crate) struct Layout {
    pub bounds: Bounds<Pixels>,
    pub text_x: Pixels,
    pub rows: Vec<Row>,
}

pub(crate) struct EditorElement {
    pub editor: Entity<Editor>,
}

pub(crate) struct Prepaint {
    layout: Layout,
    text_bounds: Bounds<Pixels>,
    current_line: Option<PaintQuad>,
    /// Occurrences de la recherche, sous la sélection.
    matches: Vec<PaintQuad>,
    selections: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
}

fn shape(text: SharedString, font: &Font, color: Hsla, window: &Window) -> ShapedLine {
    shape_colored(text, font, color, None, &[], window)
}

/// `colors` : plages affichées (triées, disjointes) et leur couleur ; le reste
/// prend `color`. `underline` : composition en cours.
fn shape_colored(
    text: SharedString,
    font: &Font,
    color: Hsla,
    underline: Option<Range<usize>>,
    colors: &[(Range<usize>, Hsla)],
    window: &Window,
) -> ShapedLine {
    let len = text.len();
    let marked = underline.unwrap_or(0..0);
    let mut cuts: Vec<usize> = vec![0, len, marked.start.min(len), marked.end.min(len)];
    for (range, _) in colors {
        cuts.push(range.start.min(len));
        cuts.push(range.end.min(len));
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut runs: Vec<TextRun> = Vec::with_capacity(cuts.len());
    let mut next_color = 0;
    for pair in cuts.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        while next_color < colors.len() && colors[next_color].0.end <= start {
            next_color += 1;
        }
        let run_color = colors
            .get(next_color)
            .filter(|(range, _)| range.start <= start)
            .map_or(color, |(_, color)| *color);
        let underline = (start >= marked.start && end <= marked.end && !marked.is_empty()).then_some(
            UnderlineStyle { color: Some(run_color), thickness: px(1.), wavy: false },
        );
        // Deux morceaux identiques à la suite : un seul passage de mise en forme.
        match runs.last_mut() {
            Some(last) if last.color == run_color && last.underline == underline => last.len += end - start,
            _ => runs.push(TextRun {
                len: end - start,
                font: font.clone(),
                color: run_color,
                background_color: None,
                underline,
                strikethrough: None,
            }),
        }
    }
    window.text_system().shape_line(text, theme::FONT_SIZE, &runs, None)
}

/// Partie de `range` sur la ligne affichée, si elle la touche.
fn clip(range: &Range<usize>, start: usize, end: usize, line: &DisplayLine) -> Option<Range<usize>> {
    (range.start <= end && range.end >= start).then(|| {
        line.to_display(range.start.max(start) - start)
            ..line.to_display(range.end.min(end) - start)
    })
}

impl IntoElement for EditorElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepaint {
        let line_height = theme::LINE_HEIGHT;
        let muted: Hsla = theme::muted().into();
        let editor = self.editor.read(cx);
        let doc = &editor.doc;
        let head = doc.head();
        let selection = doc.selection();
        let head_line = doc.line_of(head);
        let style = window.text_style();
        let (font, text_color) = (style.font(), style.color);

        let widest = shape("0".repeat(doc.line_count().to_string().len()).into(), &font, muted, window);
        let text_left = bounds.left() + PADDING + widest.width + PADDING;
        let text_bounds = Bounds::from_corners(point(text_left, bounds.top()), bounds.bottom_right());

        let mut scroll_line = editor.scroll_line.min((doc.line_count() - 1) as f64);
        let mut scroll_x = editor.scroll_x;
        if editor.reveal_cursor {
            let rows = f64::from(bounds.size.height / line_height);
            let line = head_line as f64;
            scroll_line = scroll_line.min(line).max((line + 1. - rows).max(0.));

            let display = doc.display_line(head_line);
            let index = display.to_display(head - doc.line_start(head_line));
            let x = shape(display.text.into(), &font, muted, window).x_for_index(index);
            let visible = text_bounds.size.width - PADDING;
            scroll_x = scroll_x.min(x).max((x - visible).max(px(0.)));
        }

        let text_x = text_left - scroll_x;
        let first = scroll_line.floor() as usize;
        let offset_y = line_height * (scroll_line - first as f64) as f32;
        let count = (bounds.size.height / line_height).ceil() as usize + 1;
        let last = (first + count).min(doc.line_count());

        // Couleurs de la partie affichée de chaque ligne visible.
        let windows: Vec<Range<usize>> = (first..last)
            .map(|line| {
                let start = doc.line_start(line);
                start..doc.line_end(line).min(start + text::MAX_LINE_BYTES)
            })
            .collect();
        let mut colors = match &editor.highlighter {
            Some(h) if h.tree.is_some() => {
                h.grammar.highlight_windows(h.tree.as_ref().unwrap(), doc.rope(), &windows)
            }
            _ => Vec::new(),
        }
        .into_iter();

        let mut rows = Vec::with_capacity(count);
        let mut selections = Vec::new();
        let mut matches = Vec::new();
        let mut current_line = None;
        let mut cursor = None;
        for line in first..last {
            let y = bounds.top() + line_height * (line - first) as f32 - offset_y;
            let (start, end) = (doc.line_start(line), doc.line_end(line));
            let display = doc.display_line(line);
            let marked = doc.marked.as_ref().and_then(|m| clip(m, start, end, &display));
            let spans: Vec<(Range<usize>, Hsla)> = colors
                .next()
                .unwrap_or_default()
                .into_iter()
                .map(|(range, kind)| {
                    let range = display.to_display(range.start - start)..display.to_display(range.end - start);
                    (range, theme::highlight(kind).into())
                })
                .collect();
            let shaped = shape_colored(display.text.clone().into(), &font, text_color, marked, &spans, window);

            if line == head_line {
                current_line = Some(fill(
                    Bounds::new(point(bounds.left(), y), size(bounds.size.width, line_height)),
                    theme::current_line(),
                ));
                let x = text_x + shaped.x_for_index(display.to_display(head - start));
                cursor = Some(fill(
                    Bounds::new(point(x, y), size(CURSOR_WIDTH, line_height)),
                    theme::cursor(),
                ));
            }
            for (found, current) in crate::find::visible_matches(editor.find.as_ref(), start, end) {
                if let Some(range) = clip(found, start, end, &display) {
                    let left = shaped.x_for_index(range.start);
                    let right = shaped.x_for_index(range.end).max(left + px(2.));
                    matches.push(fill(
                        Bounds::from_corners(point(text_x + left, y), point(text_x + right, y + line_height)),
                        if current { theme::find_current() } else { theme::find_match() },
                    ));
                }
            }
            if !selection.is_empty()
                && let Some(range) = clip(&selection, start, end, &display)
            {
                let left = shaped.x_for_index(range.start);
                let mut right = shaped.x_for_index(range.end);
                // Un petit bord montre que le saut de ligne est sélectionné.
                if selection.end > end {
                    right += px(6.);
                }
                selections.push(fill(
                    Bounds::from_corners(
                        point(text_x + left, y),
                        point(text_x + right, y + line_height),
                    ),
                    theme::selection(),
                ));
            }

            let color = if line == head_line { text_color } else { muted };
            let number = shape((line + 1).to_string().into(), &font, color, window);
            rows.push(Row { start, y, display, shaped, number });
        }

        self.editor.update(cx, |editor, _| {
            editor.scroll_line = scroll_line;
            editor.scroll_x = scroll_x;
            editor.reveal_cursor = false;
        });
        Prepaint {
            layout: Layout { bounds, text_x, rows },
            text_bounds,
            current_line,
            matches,
            selections,
            cursor,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut Prepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.editor.read(cx).focus_handle.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.editor.clone()), cx);

        let layout = &prepaint.layout;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(quad) = prepaint.current_line.take() {
                window.paint_quad(quad);
            }
            for row in &layout.rows {
                let x = prepaint.text_bounds.left() - PADDING - row.number.width;
                let _ = row.number.paint(point(x, row.y), theme::LINE_HEIGHT, window, cx);
            }
        });
        let mask = ContentMask { bounds: prepaint.text_bounds };
        window.with_content_mask(Some(mask), |window| {
            for quad in prepaint.matches.drain(..).chain(prepaint.selections.drain(..)) {
                window.paint_quad(quad);
            }
            for row in &layout.rows {
                let origin = point(layout.text_x, row.y);
                let _ = row.shaped.paint(origin, theme::LINE_HEIGHT, window, cx);
            }
            if focus.is_focused(window)
                && let Some(cursor) = prepaint.cursor.take()
            {
                window.paint_quad(cursor);
            }
        });

        let layout = Layout {
            bounds,
            text_x: prepaint.layout.text_x,
            rows: std::mem::take(&mut prepaint.layout.rows),
        };
        let input = self.editor.update(cx, |editor, _| {
            editor.layout = Some(layout);
            editor.latency.painted()
        });
        if let Some(input) = input {
            let editor = self.editor.clone();
            window.on_next_frame(move |_, cx| {
                editor.update(cx, |editor, _| editor.latency.next_frame(input));
            });
        }
    }
}
