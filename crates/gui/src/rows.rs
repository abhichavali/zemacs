//! The rows of a [`List`](crate::List): a table of text, and which of its rows a
//! filter leaves.
//!
//! The table is one string of lines and tabs, as it came from wherever it came
//! from, with an index over it. Nothing in it is ever a form of Lisp's.

/// Rows of cells.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    text: String,
    /// `text` in lower case where that has the same length, which is what a filter
    /// reads. A few letters change length (`İ`), and a row with one is searched as
    /// it is written.
    lower: String,
    /// Where each cell ends, `columns` to a row.
    ends: Vec<u32>,
    /// Where each row begins.
    starts: Vec<u32>,
    columns: usize,
}

impl Rows {
    /// A line to a row and a tab between cells. A row is as wide as the first, so
    /// one cut short has empty cells.
    pub fn new(text: String) -> Rows {
        let lower = text
            .chars()
            .map(|c| {
                let mut low = c.to_lowercase();
                match (low.next(), low.next()) {
                    (Some(l), None) if l.len_utf8() == c.len_utf8() => l,
                    _ => c,
                }
            })
            .collect();
        let columns = text.lines().next().map_or(0, |l| l.split('\t').count());
        let (mut ends, mut starts, mut at) = (Vec::new(), Vec::new(), 0u32);
        for line in text.split_terminator('\n') {
            starts.push(at);
            let mut end = at;
            let mut cells = line.split('\t');
            for col in 0..columns {
                if let Some(cell) = cells.next() {
                    end += cell.len() as u32 + u32::from(col > 0);
                }
                ends.push(end);
            }
            at += line.len() as u32 + 1;
        }
        Rows { text, lower, ends, starts, columns }
    }

    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    fn range(&self, row: usize, col: usize) -> std::ops::Range<usize> {
        if row >= self.len() || col >= self.columns {
            return 0..0;
        }
        let n = row * self.columns + col;
        let end = self.ends[n] as usize;
        let start = match col {
            0 => self.starts[row] as usize,
            _ => (self.ends[n - 1] as usize + 1).min(end),
        };
        start..end
    }

    /// The text of one cell; that of a cell there is none of is empty.
    pub fn cell(&self, row: usize, col: usize) -> &str {
        &self.text[self.range(row, col)]
    }

    /// The rows with every one of `words` in some column of `search`, and a value
    /// `keep` allows in each column it names. A cell may hold several values with a
    /// comma and a space between them, as tags do, and then one is enough.
    ///
    /// Best first when something was typed: a row whose earliest column begins with
    /// the words, then one where a word of it does, then the rest. In the table's
    /// own order within each, which is the order the reader knows.
    pub fn filter(&self, words: &str, search: &[u16], keep: &[(u16, Vec<String>)]) -> Vec<u32> {
        let words = words.to_lowercase();
        let words: Vec<&str> = words.split_whitespace().collect();
        let mut out: Vec<(usize, u32)> = Vec::with_capacity(self.len());
        for row in 0..self.len() {
            let allowed = |(col, any): &(u16, Vec<String>)| {
                let cell = self.cell(row, usize::from(*col));
                any.iter().any(|v| v == cell || cell.split(", ").any(|c| c == v))
            };
            if !keep.iter().all(allowed) {
                continue;
            }
            let mut rank = 0;
            let found = words.iter().all(|word| {
                let best = search.iter().enumerate().filter_map(|(n, &col)| {
                    let cell = &self.lower[self.range(row, usize::from(col))];
                    let at = cell.find(word)?;
                    let begins = at == 0 || cell[..at].chars().next_back().is_some_and(|c| !c.is_alphanumeric());
                    Some(4 * n + if at == 0 { 0 } else if begins { 1 } else { 2 })
                });
                best.min().map(|r| rank = rank.max(r)).is_some()
            });
            if found {
                out.push((rank, row as u32));
            }
        }
        if !words.is_empty() {
            out.sort_unstable();
        }
        out.into_iter().map(|(_, row)| row).collect()
    }
}
