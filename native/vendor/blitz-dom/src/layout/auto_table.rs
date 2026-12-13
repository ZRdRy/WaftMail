//! WAFTMAIL: WebKit-compatible automatic table layout.
//!
//! Blitz lays tables out as CSS grids, which sizes `auto` columns with the grid track
//! sizing algorithm. Mail is built almost entirely from tables, and the grid algorithm
//! distributes width differently from browsers (it grows all auto tracks equally from
//! their min-content size instead of in proportion to their max-content size, ignores
//! percentage cells, etc). This module ports WebKit's `AutoTableLayout`
//! (`Source/WebCore/rendering/AutoTableLayout.cpp`) so column widths match what the
//! current WebView reader shows. The resulting widths are handed to the grid as fixed
//! tracks; the grid still handles rows, row spans and vertical alignment.

/// A column or cell width as the table algorithm sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum WidthSpec {
    Auto,
    /// A border-box width in CSS px
    Fixed(f32),
    /// A percentage (0–100)
    Percent(f32),
}

impl WidthSpec {
    fn is_auto(self) -> bool {
        matches!(self, WidthSpec::Auto)
    }
    fn is_fixed(self) -> bool {
        matches!(self, WidthSpec::Fixed(_))
    }
    fn is_percent(self) -> bool {
        matches!(self, WidthSpec::Percent(_))
    }
    fn percent(self) -> f32 {
        match self {
            WidthSpec::Percent(p) => p,
            _ => 0.0,
        }
    }
    fn value(self) -> f32 {
        match self {
            WidthSpec::Fixed(v) | WidthSpec::Percent(v) => v,
            WidthSpec::Auto => 0.0,
        }
    }
}

/// One table cell, with its preferred widths already measured.
#[derive(Debug, Clone)]
pub(crate) struct CellInput {
    /// First effective column the cell occupies
    pub col: usize,
    /// Number of effective columns the cell occupies
    pub eff_span: usize,
    /// The cell's `colspan` (in real columns)
    pub colspan: usize,
    /// The cell's specified width (or the width of its `<col>`)
    pub width: WidthSpec,
    /// Whether the cell has children, a border, padding or a background
    pub has_content: bool,
    /// Min-content border-box width
    pub min: f32,
    /// Max-content border-box width
    pub max: f32,
}

#[derive(Debug, Clone)]
struct Column {
    width: WidthSpec,
    min: f32,
    max: f32,
    eff_width: WidthSpec,
    eff_min: f32,
    eff_max: f32,
    empty_cells_only: bool,
    computed: f32,
}

/// Upper bound on table widths produced by percentage scaling (as in WebKit)
const TABLE_MAX_WIDTH: f32 = 1_000_000.0;
/// WebKit's limit on a cell's specified width (from KHTML's 16 bit widths)
const CELL_MAX_WIDTH: f32 = 32760.0;

pub(crate) struct AutoTableLayout {
    columns: Vec<Column>,
    span_max: f32,
}

impl AutoTableLayout {
    /// `column_widths` holds the widths of `<col>` elements that map to exactly one
    /// effective column. `spacing` is the horizontal border-spacing (0 when collapsed).
    pub(crate) fn new(column_widths: &[WidthSpec], cells: &[CellInput], spacing: f32) -> Self {
        let n = column_widths.len();
        let mut columns: Vec<Column> = column_widths
            .iter()
            .map(|&width| {
                // `AutoTableLayout::fullRecalc`: zero col widths are treated as auto
                let width = if width.value() == 0.0 {
                    WidthSpec::Auto
                } else {
                    width
                };
                Column {
                    width,
                    min: 0.0,
                    max: match width {
                        WidthSpec::Fixed(v) => v,
                        _ => 0.0,
                    },
                    eff_width: WidthSpec::Auto,
                    eff_min: 0.0,
                    eff_max: 0.0,
                    empty_cells_only: true,
                    computed: 0.0,
                }
            })
            .collect();

        // `recalcColumn`, for each column in turn
        let mut span_cells: Vec<&CellInput> = Vec::new();
        for (col_idx, column) in columns.iter_mut().enumerate() {
            let mut max_contributor: Option<usize> = None;
            for (cell_idx, cell) in cells.iter().enumerate() {
                if cell.col != col_idx {
                    continue;
                }
                if cell.has_content {
                    column.empty_cells_only = false;
                }
                // WAFTMAIL: current WebKit no longer gives a column a cell originates in a
                // min/max width of at least 1px (its floor is now 0): a cell with nothing
                // in flow, like an empty `<span>` or an absolutely positioned box, makes a
                // column 0px wide, not 1px, so a shrink-to-fit table isn't 1px wider. A
                // spanning cell still gives the first column it spans a min width of 1px if
                // it has any max width (below).

                if cell.colspan == 1 {
                    column.min = column.min.max(cell.min);
                    if cell.max > column.max {
                        column.max = cell.max;
                        max_contributor = Some(cell_idx);
                    }
                    let width = match cell.width {
                        WidthSpec::Fixed(v) => WidthSpec::Fixed(v.clamp(0.0, CELL_MAX_WIDTH)),
                        WidthSpec::Percent(p) => WidthSpec::Percent(p.max(0.0)),
                        WidthSpec::Auto => WidthSpec::Auto,
                    };
                    match width {
                        WidthSpec::Fixed(w) => {
                            // A zero width is ignored, and percentages win over lengths
                            if w > 0.0 && !column.width.is_percent() {
                                if let WidthSpec::Fixed(current) = column.width {
                                    // Nav/IE weirdness
                                    if w > current
                                        || (current == w && max_contributor == Some(cell_idx))
                                    {
                                        column.width = WidthSpec::Fixed(w);
                                    }
                                } else {
                                    column.width = WidthSpec::Fixed(w);
                                }
                            }
                        }
                        WidthSpec::Percent(p) => {
                            if p > 0.0
                                && (!column.width.is_percent() || p > column.width.percent())
                            {
                                column.width = WidthSpec::Percent(p);
                            }
                        }
                        WidthSpec::Auto => {}
                    }
                } else {
                    column.min = column.min.max(if cell.max > 0.0 { 1.0 } else { 0.0 });
                    span_cells.push(cell);
                }
            }
            column.max = column.max.max(column.min);
        }

        // `insertSpanCell` keeps the list sorted by colspan, inserting each cell before
        // the first cell whose span is at least as large
        let mut sorted: Vec<&CellInput> = Vec::with_capacity(span_cells.len());
        for cell in span_cells {
            let pos = sorted
                .iter()
                .position(|other| cell.colspan <= other.colspan)
                .unwrap_or(sorted.len());
            sorted.insert(pos, cell);
        }

        let mut layout = AutoTableLayout {
            columns,
            span_max: 0.0,
        };
        debug_assert_eq!(layout.columns.len(), n);
        layout.span_max = layout.calc_effective_width(&sorted, spacing);
        layout
    }

    /// `AutoTableLayout::calcEffectiveLogicalWidth`: distribute the widths of cells
    /// spanning several columns over those columns.
    fn calc_effective_width(&mut self, span_cells: &[&CellInput], spacing: f32) -> f32 {
        let cols = &mut self.columns;
        let n = cols.len();
        let mut max_width: f32 = 0.0;
        for col in cols.iter_mut() {
            col.eff_width = col.width;
            col.eff_min = col.min;
            col.eff_max = col.max;
        }

        for cell in span_cells {
            let mut cell_width = cell.width;
            if cell_width.value() == 0.0 {
                cell_width = WidthSpec::Auto;
            }
            let eff_col = cell.col;
            let mut last_col = eff_col;
            let mut cell_min = cell.min + spacing;
            let mut cell_max = cell.max + spacing;
            let mut total_percent: f32 = 0.0;
            let mut span_min: f32 = 0.0;
            let mut span_max: f32 = 0.0;
            let mut all_percent = true;
            let mut all_fixed = true;
            let mut have_auto = false;
            let mut span_empty_only = true;
            let mut fixed_width: f32 = 0.0;
            let mut remaining = cell.eff_span;
            while last_col < n && remaining > 0 {
                let col = &mut cols[last_col];
                let mut handled = false;
                match col.width {
                    WidthSpec::Percent(p) => {
                        total_percent += p;
                        all_fixed = false;
                        handled = true;
                    }
                    WidthSpec::Fixed(v) if v > 0.0 => {
                        fixed_width += v;
                        all_percent = false;
                        handled = true;
                    }
                    _ => {}
                }
                if !handled {
                    have_auto = true;
                    // Don't let the spanning cell overwrite a percentage column width
                    if !col.eff_width.is_percent() {
                        col.eff_width = WidthSpec::Auto;
                        all_percent = false;
                    } else {
                        total_percent += col.eff_width.percent();
                    }
                    all_fixed = false;
                }
                if !col.empty_cells_only {
                    span_empty_only = false;
                }
                remaining -= 1;
                span_min += col.eff_min;
                span_max += col.eff_max;
                last_col += 1;
                cell_min -= spacing;
                cell_max -= spacing;
            }

            // Adjust the table max width if needed
            if let WidthSpec::Percent(cell_percent) = cell_width {
                if total_percent > cell_percent || all_percent {
                    // Can't satisfy this condition, treat as variable
                    cell_width = WidthSpec::Auto;
                } else {
                    max_width = max_width.max(span_max.max(cell_max) * 100.0 / cell_percent);
                    // All non-percent columns in the span get percent values to sum up correctly
                    let mut percent_missing = cell_percent - total_percent;
                    let mut total_width: f32 = 0.0;
                    for col in &cols[eff_col..last_col] {
                        if !col.eff_width.is_percent() {
                            total_width += col.eff_max;
                        }
                    }
                    for col in &mut cols[eff_col..last_col] {
                        if total_width <= 0.0 {
                            break;
                        }
                        if !col.eff_width.is_percent() {
                            let percent = percent_missing * col.eff_max / total_width;
                            total_width -= col.eff_max;
                            percent_missing -= percent;
                            col.eff_width = if percent > 0.0 {
                                WidthSpec::Percent(percent)
                            } else {
                                WidthSpec::Auto
                            };
                        }
                    }
                }
            }

            // Make sure the min and max widths of the spanning cell are honoured
            if cell_min > span_min {
                if all_fixed {
                    for col in &mut cols[eff_col..last_col] {
                        if fixed_width <= 0.0 {
                            break;
                        }
                        let width = col.eff_min.max(cell_min * col.width.value() / fixed_width);
                        fixed_width -= col.width.value();
                        cell_min -= width;
                        col.eff_min = width;
                    }
                } else if all_percent {
                    // Split the span's min and max widths following the percentages
                    let mut allocated_min = 0.0;
                    let mut allocated_max = 0.0;
                    for col in &mut cols[eff_col..last_col] {
                        let percent = if col.width.is_percent() {
                            col.width.percent()
                        } else {
                            col.eff_width.percent()
                        };
                        let col_min = percent * cell_min / total_percent;
                        let col_max = percent * cell_max / total_percent;
                        col.eff_min = col.eff_min.max(col_min);
                        col.eff_max = col_max;
                        allocated_min += col_min;
                        allocated_max += col_max;
                    }
                    debug_assert!(allocated_min <= cell_min + 0.01);
                    cell_max -= allocated_max;
                } else {
                    let mut remaining_max = span_max;
                    let mut remaining_min = span_min;
                    // Give min to variable first, to fixed second, and to others third
                    for col in &mut cols[eff_col..last_col] {
                        if remaining_max < 0.0 {
                            break;
                        }
                        if col.width.is_fixed() && have_auto && fixed_width <= cell_min {
                            let col_min = col.eff_min.max(col.width.value());
                            fixed_width -= col.width.value();
                            remaining_min -= col.eff_min;
                            remaining_max -= col.eff_max;
                            cell_min -= col_min;
                            col.eff_min = col_min;
                        }
                    }
                    for col in &mut cols[eff_col..last_col] {
                        if !(remaining_max >= 0.0 && remaining_min < cell_min) {
                            break;
                        }
                        if !(col.width.is_fixed() && have_auto && fixed_width <= cell_min) {
                            let mut col_min = col.eff_min.max(if remaining_max != 0.0 {
                                cell_min * col.eff_max / remaining_max
                            } else {
                                cell_min
                            });
                            col_min = col_min.min(col.eff_min + (cell_min - remaining_min));
                            remaining_max -= col.eff_max;
                            remaining_min -= col.eff_min;
                            cell_min -= col_min;
                            col.eff_min = col_min;
                        }
                    }
                }
            }
            if !cell_width.is_percent() {
                if cell_max > span_max {
                    let mut span_max = span_max;
                    for col in &mut cols[eff_col..last_col] {
                        if span_max < 0.0 {
                            break;
                        }
                        let col_max = col.eff_max.max(if span_max != 0.0 {
                            cell_max * col.eff_max / span_max
                        } else {
                            cell_max
                        });
                        span_max -= col.eff_max;
                        cell_max -= col_max;
                        col.eff_max = col_max;
                    }
                }
            } else {
                for col in &mut cols[eff_col..last_col] {
                    col.max = col.max.max(col.min);
                }
            }
            // Treat span ranges consisting of empty cells only as if they had content
            if span_empty_only {
                for col in &mut cols[eff_col..last_col] {
                    col.empty_cells_only = false;
                }
            }
        }
        max_width.min(i32::MAX as f32 / 2.0)
    }

    /// `AutoTableLayout::computeIntrinsicLogicalWidths`: the table's min-content and
    /// max-content widths, excluding borders, padding and border-spacing.
    pub(crate) fn intrinsic_widths(&self, scale_columns: bool) -> (f32, f32) {
        // 0% is substituted by a tiny percentage to avoid division by zero
        const EPSILON: f32 = 1.0 / 128.0;
        let mut min = 0.0f32;
        let mut max = 0.0f32;
        let mut max_percent = 0.0f32;
        let mut max_non_percent = 0.0f32;
        let mut remaining_percent = 100.0f32;
        for col in &self.columns {
            min += col.eff_min;
            max += col.eff_max;
            if scale_columns {
                if let WidthSpec::Percent(p) = col.eff_width {
                    let percent = p.min(remaining_percent);
                    let width = col.eff_max * 100.0 / percent.max(EPSILON);
                    max_percent = max_percent.max(width);
                    remaining_percent -= percent;
                } else {
                    max_non_percent += col.eff_max;
                }
            }
        }
        if scale_columns {
            max_non_percent = max_non_percent * 100.0 / remaining_percent.max(EPSILON);
            max = max.max(max_non_percent.min(TABLE_MAX_WIDTH));
            max = max.max(max_percent.min(TABLE_MAX_WIDTH));
        }
        max = max.max(self.span_max);
        (min, max)
    }

    /// `AutoTableLayout::layout`: distribute `table_width` (the table's width less its
    /// borders, padding and border-spacing) over the columns.
    pub(crate) fn layout(&mut self, table_width: f32) -> Vec<f32> {
        let cols = &mut self.columns;
        let n = cols.len();
        let mut available = table_width;
        let mut have_percent = false;
        let mut num_auto = 0usize;
        let mut num_fixed = 0usize;
        let mut total_auto = 0.0f32;
        let mut total_fixed = 0.0f32;
        let mut total_percent = 0.0f32;
        let mut alloc_auto = 0.0f32;
        let mut num_auto_empty_cells_only = 0usize;

        // Fill up every column with its min width
        for col in cols.iter_mut() {
            col.computed = col.eff_min;
            available -= col.eff_min;
            match col.eff_width {
                WidthSpec::Percent(p) => {
                    have_percent = true;
                    total_percent += p;
                }
                WidthSpec::Fixed(_) => {
                    num_fixed += 1;
                    total_fixed += col.eff_max;
                }
                WidthSpec::Auto => {
                    if col.empty_cells_only {
                        num_auto_empty_cells_only += 1;
                    } else {
                        num_auto += 1;
                        total_auto += col.eff_max;
                        alloc_auto += col.computed;
                    }
                }
            }
        }

        // Allocate width to percent columns
        if available > 0.0 && have_percent {
            for col in cols.iter_mut() {
                if let WidthSpec::Percent(p) = col.eff_width {
                    let width = col.eff_min.max(table_width * p / 100.0);
                    available += col.computed - width;
                    col.computed = width;
                }
            }
            if total_percent > 100.0 {
                // Remove over-allocated space from the last columns
                let mut excess = table_width * (total_percent - 100.0) / 100.0;
                for col in cols.iter_mut().rev() {
                    if col.eff_width.is_percent() {
                        let width = col.computed;
                        let reduction = width.min(excess);
                        excess -= reduction;
                        let new_width = col.eff_min.max(width - reduction);
                        available += width - new_width;
                        col.computed = new_width;
                    }
                }
            }
        }

        // Then allocate width to fixed columns
        if available > 0.0 {
            for col in cols.iter_mut() {
                if let WidthSpec::Fixed(w) = col.eff_width {
                    if w > col.computed {
                        available += col.computed - w;
                        col.computed = w;
                    }
                }
            }
        }

        // Now satisfy auto columns. WAFTMAIL: when all of them have a max width of 0 (as
        // cells with nothing in flow do now), they share the width equally, as in WebKit.
        if available > 0.0 && num_auto > 0 {
            available += alloc_auto; // this gets redistributed
            let equal_width = (total_auto == 0.0).then(|| available / num_auto as f32);
            for col in cols.iter_mut() {
                if !col.eff_width.is_auto() || col.empty_cells_only {
                    continue;
                }
                let candidate = equal_width.unwrap_or(available * col.eff_max / total_auto);
                let width = col.computed.max(candidate);
                available -= width;
                col.computed = width;
                if equal_width.is_none() {
                    total_auto -= col.eff_max;
                    if total_auto <= 0.0 {
                        break;
                    }
                }
            }
        }

        // Spread over fixed columns
        if available > 0.0 && num_fixed > 0 {
            for col in cols.iter_mut() {
                if col.eff_width.is_fixed() {
                    let width = available * col.eff_max / total_fixed;
                    available -= width;
                    total_fixed -= col.eff_max;
                    col.computed += width;
                }
            }
        }

        // Spread over percent columns
        if available > 0.0 && have_percent && total_percent < 100.0 {
            for col in cols.iter_mut() {
                if let WidthSpec::Percent(p) = col.eff_width {
                    let width = available * p / total_percent;
                    available -= width;
                    total_percent -= p;
                    col.computed += width;
                    if available == 0.0 || total_percent == 0.0 {
                        break;
                    }
                }
            }
        }

        // Spread over the rest
        if available > 0.0 && n > num_auto_empty_cells_only {
            let mut total = (n - num_auto_empty_cells_only) as f32;
            for col in cols.iter_mut().rev() {
                // Auto columns with empty cells only don't get any width
                if col.eff_width.is_auto() && col.empty_cells_only {
                    continue;
                }
                let width = available / total;
                available -= width;
                total -= 1.0;
                col.computed += width;
            }
        }

        // WAFTMAIL: all columns are auto ones with only empty cells: they share it equally
        if available > 0.0 && num_auto_empty_cells_only > 0 && n == num_auto_empty_cells_only {
            let width = available / n as f32;
            for col in cols.iter_mut() {
                col.computed = width;
                available -= width;
            }
        }

        // If over-allocated, reduce every column according to the difference between
        // its desired width and its min width (the reverse of how they were grown)
        for kind in [Kind::Auto, Kind::Fixed, Kind::Percent] {
            if available < 0.0 {
                shrink_columns(cols, kind, &mut available);
            }
        }

        // Column positions are LayoutUnits (1/64px), rounded up
        cols.iter()
            .map(|col| (col.computed * 64.0).ceil() / 64.0)
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Auto,
    Fixed,
    Percent,
}

fn kind_of(width: WidthSpec) -> Kind {
    match width {
        WidthSpec::Auto => Kind::Auto,
        WidthSpec::Fixed(_) => Kind::Fixed,
        WidthSpec::Percent(_) => Kind::Percent,
    }
}

/// `AutoTableLayout::shrinkColumnWidth`
fn shrink_columns(cols: &mut [Column], kind: Kind, available: &mut f32) {
    let mut beyond_min: f32 = cols
        .iter()
        .filter(|col| kind_of(col.eff_width) == kind)
        .map(|col| col.computed - col.eff_min)
        .sum();
    for col in cols.iter_mut().rev() {
        if beyond_min <= 0.0 {
            break;
        }
        if kind_of(col.eff_width) == kind {
            let diff = col.computed - col.eff_min;
            let reduce = *available * diff / beyond_min;
            col.computed += reduce;
            *available -= reduce;
            beyond_min -= diff;
            if *available >= 0.0 {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(col: usize, min: f32, max: f32) -> CellInput {
        CellInput {
            col,
            eff_span: 1,
            colspan: 1,
            width: WidthSpec::Auto,
            has_content: true,
            min,
            max,
        }
    }

    #[test]
    fn auto_columns_share_width_in_proportion_to_max_width() {
        let cells = [cell(0, 10.0, 100.0), cell(1, 10.0, 300.0)];
        let mut layout = AutoTableLayout::new(&[WidthSpec::Auto; 2], &cells, 0.0);
        assert_eq!(layout.intrinsic_widths(true), (20.0, 400.0));
        assert_eq!(layout.layout(200.0), vec![50.0, 150.0]);
    }

    #[test]
    fn min_widths_win_when_space_is_short() {
        let cells = [cell(0, 150.0, 200.0), cell(1, 10.0, 300.0)];
        let mut layout = AutoTableLayout::new(&[WidthSpec::Auto; 2], &cells, 0.0);
        let widths = layout.layout(200.0);
        assert_eq!(widths[0], 150.0, "{widths:?}");
        assert_eq!(widths[1], 50.0, "{widths:?}");
    }

    #[test]
    fn extra_width_goes_to_auto_columns_by_max_width() {
        let cells = [cell(0, 10.0, 100.0), cell(1, 10.0, 300.0)];
        let mut layout = AutoTableLayout::new(&[WidthSpec::Auto; 2], &cells, 0.0);
        let widths = layout.layout(800.0);
        assert_eq!(widths, vec![200.0, 600.0]);
    }

    #[test]
    fn fixed_and_percent_columns() {
        let mut a = cell(0, 10.0, 50.0);
        a.width = WidthSpec::Fixed(120.0);
        let mut b = cell(1, 10.0, 50.0);
        b.width = WidthSpec::Percent(50.0);
        let c = cell(2, 10.0, 50.0);
        let mut layout = AutoTableLayout::new(&[WidthSpec::Auto; 3], &[a, b, c], 0.0);
        let widths = layout.layout(600.0);
        assert_eq!(widths, vec![120.0, 300.0, 180.0]);
    }

    #[test]
    fn spanning_cell_widens_columns() {
        let a = cell(0, 10.0, 50.0);
        let b = cell(1, 10.0, 50.0);
        let span = CellInput {
            col: 0,
            eff_span: 2,
            colspan: 2,
            width: WidthSpec::Auto,
            has_content: true,
            min: 10.0,
            max: 302.0,
        };
        let layout = AutoTableLayout::new(&[WidthSpec::Auto; 2], &[a, b, span], 2.0);
        assert_eq!(layout.intrinsic_widths(true).1, 300.0);
    }
}
