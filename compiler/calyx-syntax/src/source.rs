/// A half-open byte range `[start, end)` into a source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self {
            start: start as u32,
            end: end as u32,
        }
    }
}

/// A 1-based line and column (columns count characters, not bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineCol {
    pub line: u32,
    pub col: u32,
}

/// A named source file with a precomputed line index. A program with
/// `import`s is its files one after the other, each starting on a line of
/// its own: positions say in which file, and lines count from its start.
#[derive(Debug, Clone)]
pub struct Source {
    pub name: String,
    pub text: String,
    line_starts: Vec<u32>,
    /// Where each file starts in `text`, and its name. The first is `name`.
    files: Vec<(u32, String)>,
}

impl Source {
    pub fn new(name: impl Into<String>, text: impl Into<String>) -> Self {
        let text = text.into();
        let line_starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i as u32 + 1))
            .collect();
        let name = name.into();
        Self {
            files: vec![(0, name.clone())],
            name,
            text,
            line_starts,
        }
    }

    /// Several files as one program, the first one first: each ends with a
    /// line end, so the next starts at the beginning of a line.
    pub fn with_files(files: &[(String, String)]) -> Self {
        let mut text = String::new();
        let mut starts = Vec::new();
        for (name, t) in files {
            starts.push((text.len() as u32, name.clone()));
            text.push_str(t);
            if !text.ends_with('\n') {
                text.push('\n');
            }
        }
        let mut src = Source::new(files.first().map_or("", |f| f.0.as_str()), text);
        if !starts.is_empty() {
            src.files = starts;
        }
        src
    }

    /// The files, `(start, name)`, the program's own first.
    pub fn files(&self) -> &[(u32, String)] {
        &self.files
    }

    /// Which file `offset` is in: its index in [`Source::files`].
    pub fn file_index(&self, offset: u32) -> usize {
        match self.files.binary_search_by_key(&offset, |(s, _)| *s) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        }
    }

    /// The name of the file `offset` is in.
    pub fn file_name(&self, offset: u32) -> &str {
        &self.files[self.file_index(offset)].1
    }

    fn line_of(&self, offset: u32) -> usize {
        match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        }
    }

    /// The line and column of `offset`, in the file it is in.
    pub fn line_col(&self, offset: u32) -> LineCol {
        let line = self.line_of(offset);
        let first = self.line_of(self.files[self.file_index(offset)].0);
        let line_start = self.line_starts[line] as usize;
        let col = self.text[line_start..offset as usize].chars().count();
        LineCol {
            line: (line - first) as u32 + 1,
            col: col as u32 + 1,
        }
    }

    pub fn slice(&self, span: Span) -> &str {
        &self.text[span.start as usize..span.end as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_files_count_lines_from_their_own_start() {
        let src = Source::with_files(&[
            ("a.clyx".into(), "x\ny".into()),
            ("lib/b.clyx".into(), "one\ntwo\n".into()),
        ]);
        assert_eq!(src.text, "x\ny\none\ntwo\n");
        let two = src.text.find("two").unwrap() as u32;
        assert_eq!(src.file_name(two), "lib/b.clyx");
        assert_eq!(src.line_col(two), LineCol { line: 2, col: 1 });
        let y = src.text.find('y').unwrap() as u32;
        assert_eq!(src.file_name(y), "a.clyx");
        assert_eq!(src.line_col(y), LineCol { line: 2, col: 1 });
    }

    #[test]
    fn line_col_counts_characters() {
        let src = Source::new("t", "ab\nçãx\n");
        assert_eq!(src.line_col(0), LineCol { line: 1, col: 1 });
        assert_eq!(src.line_col(3), LineCol { line: 2, col: 1 });
        // "ç" and "ã" are two bytes each; "x" starts at byte 7.
        assert_eq!(src.line_col(7), LineCol { line: 2, col: 3 });
    }
}
