use helix_core::Position;

use helix_view::theme::Style;

use crate::ui::document::{LinePos, TextRenderer};
use crate::ui::text_decorations::Decoration;

pub enum LineBlame {
    OneLine((usize, String)),
    // Optimization: Use `Vec<T>` insted of `HashMap<usize, T>`
    // because we know that the amount of lines visible in the viewport X3 cannot be a very large number,
    // most likely up to a few hundred. In the absolute extreme case, maybe 5,000.
    ManyLines(Vec<Option<String>>),
}

pub struct InlineBlame {
    lines: LineBlame,
    style: Style,
}

impl InlineBlame {
    pub fn new(style: Style, lines: LineBlame) -> Self {
        InlineBlame { style, lines }
    }
}

impl Decoration for InlineBlame {
    fn render_virt_lines(
        &mut self,
        renderer: &mut TextRenderer,
        pos: LinePos,
        virt_off: Position,
    ) -> Position {
        // Only render inline blame on the last visual line
        // This prevents it being rendered multiple times per line, if the
        // line is wrapping.
        //
        // We want to render it on the last visual line because unless the user
        // has `soft-wrap.wrap-at-text-width` enabled, for a document line that wraps
        // there will only be space to render inline blame at the last doc line
        if !pos.is_last_visual_line {
            return Position::new(0, 0);
        }

        let blame = match &self.lines {
            LineBlame::OneLine((line, blame)) => {
                if line == &pos.doc_line {
                    // do not draw inline blame for lines that have no content in them
                    blame
                } else {
                    return Position::new(0, 0);
                }
            }
            LineBlame::ManyLines(lines) => {
                if let Some(Some(blame)) = lines.get(pos.doc_line) {
                    blame
                } else {
                    // do not draw inline blame for lines that have no content in them
                    return Position::new(0, 0);
                }
            }
        };

        const PADDING: usize = 6;
        let column = virt_off.col + PADDING;
        if !renderer.column_in_bounds(column, 1) {
            return Position::new(0, 0);
        }
        let start = (column - renderer.offset.col) as u16;
        let x = renderer.viewport.x + start;
        let (end, _) = renderer.set_string_truncated(
            x,
            pos.visual_line,
            blame,
            usize::from(renderer.viewport.width - start),
            |_| self.style,
            true,
            false,
        );
        Position::new(0, PADDING + usize::from(end.saturating_sub(x)))
    }
}
