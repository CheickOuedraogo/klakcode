//! Ligne telle qu'affichée : les tabulations y sont remplacées par des espaces.

const TAB_WIDTH: usize = 4;

/// Au-delà, une ligne est tronquée à l'affichage (fichiers minifiés).
pub(crate) const MAX_LINE_BYTES: usize = 10_000;

struct Tab {
    source: usize,
    display: usize,
    width: usize,
}

pub struct DisplayLine {
    pub text: String,
    tabs: Vec<Tab>,
}

impl DisplayLine {
    pub(crate) fn new(line: &str) -> Self {
        let mut text = String::with_capacity(line.len());
        let mut tabs = Vec::new();
        let mut column = 0;
        for (source, c) in line.char_indices() {
            if c == '\t' {
                let width = TAB_WIDTH - column % TAB_WIDTH;
                tabs.push(Tab { source, display: text.len(), width });
                text.extend(std::iter::repeat_n(' ', width));
                column += width;
            } else {
                text.push(c);
                column += 1;
            }
        }
        Self { text, tabs }
    }

    /// Offset dans la ligne source → offset affiché.
    pub fn to_display(&self, source: usize) -> usize {
        let offset = match self.tabs.iter().rev().find(|t| t.source < source) {
            Some(t) => t.display + t.width + (source - t.source - 1),
            None => source,
        };
        offset.min(self.text.len())
    }

    /// Offset affiché → offset dans la ligne source.
    pub fn to_source(&self, display: usize) -> usize {
        match self.tabs.iter().rev().find(|t| t.display <= display) {
            Some(t) if display >= t.display + t.width => {
                t.source + 1 + (display - t.display - t.width)
            }
            Some(t) => t.source + usize::from((display - t.display) * 2 >= t.width),
            None => display,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_align_and_map_back() {
        let line = DisplayLine::new("\tab\tc");
        assert_eq!(line.text, "    ab  c");
        for (source, display) in [(0, 0), (1, 4), (3, 6), (4, 8), (5, 9)] {
            assert_eq!(line.to_display(source), display);
            assert_eq!(line.to_source(display), source);
        }
        assert_eq!(line.to_source(1), 0);
        assert_eq!(line.to_source(3), 1);
    }
}
