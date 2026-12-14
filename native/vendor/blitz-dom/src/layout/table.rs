use blitz_traits::node_id::NodeId;
use std::{ops::Range, sync::Arc};
use style::logical_geometry::WritingMode;
use style::properties::ComputedValues;
use stylo_taffy::CopyStyleGetters;

use atomic_refcell::AtomicRefCell;
use markup5ever::local_name;
use style::properties::style_structs::Border;
use style::servo_arc::Arc as ServoArc;
use style::typed_om::NumericBaseType;
use style::values::computed::calc::CalcPercentageLeaf;
use style::values::computed::length_percentage::{
    CalcLengthPercentage, CalcNode, ComputedLeaf, Unpacked as UnpackedLengthPercentage,
};
use style::values::computed::{Length, LengthPercentage};
use style::values::generics::Optional;
use style::values::specified::box_::{DisplayInside, DisplayOutside};
use style::color::AbsoluteColor;
use style::{
    Atom, computed_values::border_collapse::T as BorderCollapse,
    computed_values::table_layout::T as TableLayout, values::computed::BorderStyle,
};
use style_traits::values::specified::AllowedNumericType;
use taffy::{
    CalcHandle, DetailedGridInfo, LayoutPartialTree as _, ResolveOrZero, TrackSizingFunction,
    style_helpers,
};

use crate::BaseDocument;
use crate::layout::LayoutPassState;
use crate::layout::auto_table::WidthSpec;

use super::damage::{CONSTRUCT_BOX, CONSTRUCT_DESCENDENT, CONSTRUCT_FC};
use super::resolve_calc_value;

pub struct TableTreeWrapper<'a, 'doc> {
    pub(crate) doc: &'a mut LayoutPassState<'doc>,
    pub(crate) ctx: Arc<TableContext>,
    /// WAFTMAIL: the grid style with column tracks resolved by the automatic table
    /// layout algorithm for the current layout request (see `auto_table`)
    pub(crate) style_override: Option<taffy::Style<Atom>>,
}

// Deliberately not `Clone`: `style` may hold raw pointers into `calc_values`.
#[derive(Debug)]
pub struct TableContext {
    pub style: taffy::Style<Atom>,
    pub cells: Vec<TableCell>,
    /// Absolutely positioned descendants of the table's row groups and rows (and of the
    /// table itself). They take no part in the table grid.
    pub oof_children: Vec<(NodeId, taffy::Position)>,
    pub rows: Vec<TableRow>,
    pub columns: Vec<TableColumn>,
    pub computed_grid_info: AtomicRefCell<Option<DetailedGridInfo<Atom>>>,
    pub border_style: Option<ServoArc<Border>>,
    pub border_collapse: BorderCollapse,
    /// Backing storage for `calc()` track sizes synthesised by the table layout code.
    /// Taffy stores calc values as raw pointers, so these must outlive the `style`.
    #[allow(dead_code)]
    calc_values: Vec<LengthPercentage>,
    /// WAFTMAIL: whether the fixed table layout algorithm applies
    pub(crate) is_fixed: bool,
    /// WAFTMAIL: whether this is an HTML `<table>` (whose `width` includes its borders
    /// and padding) rather than a CSS table
    pub(crate) is_html_table: bool,
    /// WAFTMAIL: for each effective column, the width of the `<col>` that maps onto
    /// exactly that column (used by the automatic table layout algorithm)
    pub(crate) eff_column_widths: Vec<WidthSpec>,
    /// WAFTMAIL: in the collapsing border model, the resolved borders of each cell
    /// (in the order of `cells`), which the table paints after the cells' backgrounds
    pub collapsed_borders: Vec<CollapsedCellBorders>,
    /// WAFTMAIL: the table's captions, in document order. They take no part in the table
    /// grid: they are laid out above or below it (see `place_captions`).
    pub captions: Vec<NodeId>,
}

/// WAFTMAIL: one edge of a cell in the collapsing border model, after resolving the
/// conflict between the borders of the cell, its neighbour, rows, row groups, columns
/// and the table
#[derive(Debug, Clone, Copy)]
pub struct CollapsedSide {
    pub width: f32,
    pub style: BorderStyle,
    pub color: AbsoluteColor,
}

impl CollapsedSide {
    pub fn is_visible(&self) -> bool {
        self.width > 0.0 && !self.style.none_or_hidden()
    }
}

/// WAFTMAIL: the collapsed borders around one cell
#[derive(Debug, Clone, Copy)]
pub struct CollapsedCellBorders {
    pub top: CollapsedSide,
    pub right: CollapsedSide,
    pub bottom: CollapsedSide,
    pub left: CollapsedSide,
    /// The part of each border inside the cell (its layout border widths)
    pub halves: taffy::Rect<f32>,
    /// Whether the cell paints its right/bottom edge (no cell shares it)
    pub paint_right: bool,
    pub paint_bottom: bool,
}

// #[derive(Debug, Clone, Eq, PartialEq)]
// pub enum TableItemKind {
//     Row,
//     Cell,
// }

#[derive(Debug, Clone)]
pub struct TableCell {
    // kind: TableItemKind,
    pub node_id: NodeId,
    /// Index (into `TableContext::rows`) of the row the cell originates in
    pub row: u16,
    /// Index of the column the cell originates in
    pub column: u16,
    style: taffy::Style<Atom>,
    /// WAFTMAIL: the cell's `colspan`
    pub(crate) colspan: u16,
    /// WAFTMAIL: the cell's `rowspan`
    pub(crate) rowspan: u16,
    /// WAFTMAIL: the first effective column the cell occupies. Like WebKit, columns
    /// that no cell starts or ends at are merged into a single effective column.
    pub(crate) eff_column: u16,
    /// WAFTMAIL: the number of effective columns the cell occupies
    pub(crate) eff_span: u16,
    /// WAFTMAIL: the cell's specified (border-box) width
    pub(crate) width: WidthSpec,
    /// WAFTMAIL: the horizontal borders `width` includes when it is the cell's own fixed
    /// `content-box` width. In the collapsing border model these are replaced with the
    /// halves of the collapsed borders the cell lays out with, once they are known.
    pub(crate) width_border: Option<f32>,
    /// WAFTMAIL: whether the cell's own fixed width sized its column (a first-row cell
    /// without a `<col>` width): the column is adjusted with the cell's width.
    pub(crate) sized_column: bool,
    /// WAFTMAIL: whether the cell has children, a border, padding or a background
    pub(crate) has_content: bool,
}

/// Tracks the current column position while walking the table's cells, so that
/// cells are assigned the same columns Taffy's dense auto-placement will give them
/// (skipping columns still occupied by rowspan cells from earlier rows).
#[derive(Debug, Default)]
struct ColumnCursor {
    /// The column the next cell in the current row will be placed in
    col: u16,
    /// The total number of columns seen so far
    num_columns: u16,
    /// For each column, the number of rows from the current one on that it is occupied by a
    /// cell (counted down as each row starts)
    rowspans: Vec<u16>,
}

impl ColumnCursor {
    fn start_row(&mut self) {
        self.col = 0;
        for remaining in self.rowspans.iter_mut() {
            *remaining = remaining.saturating_sub(1);
        }
    }

    /// Advance past occupied columns, returning the column of the next cell
    fn next_free(&mut self) -> u16 {
        while self.rowspans.get(self.col as usize).is_some_and(|r| *r > 0) {
            self.col += 1;
        }
        self.col
    }

    /// WAFTMAIL: a row group ends: no cell spans into the next one (see `clamp_rowspans`)
    fn end_row_group(&mut self) {
        self.rowspans.fill(0);
    }

    fn place(&mut self, colspan: u16, rowspan: u16) {
        let end = self.col + colspan;
        if self.rowspans.len() < end as usize {
            self.rowspans.resize(end as usize, 0);
        }
        // WAFTMAIL: the rows the cell occupies including its own, which `start_row` counts
        // down first (with `rowspan - 1`, a `rowspan="2"` cell's column was free again in the
        // next row, so the cells there were measured into the columns to their left)
        for remaining in &mut self.rowspans[self.col as usize..end as usize] {
            *remaining = rowspan;
        }
        self.col = end;
        self.num_columns = self.num_columns.max(end);
    }
}

#[derive(Debug, Clone)]
pub struct TableColumn {
    pub node_id: NodeId,
    /// The column group (if any) that contains the column
    pub group: Option<NodeId>,
}

#[derive(Debug, Clone)]
pub struct TableRow {
    // kind: TableItemKind,
    pub node_id: NodeId,
    /// The row group (if any) that contains the row
    pub group: Option<NodeId>,
    /// The row's specified `height`, if it is a length
    pub height: Option<f32>,
    /// Whether the row or any cell originating in it (and spanning only this row) has a
    /// specified length `height`. Such rows do not receive excess table height when there
    /// are unconstrained rows to receive it instead.
    pub is_constrained: bool,
}

/// The used width of one border side: border widths are not adjusted for
/// border-style in computed styles, so a border with `none`/`hidden` style
/// must be treated as zero-width.
/// The writing mode the table's grid runs in (the table's own)
#[cfg_attr(not(feature = "writing-mode"), allow(unused_variables))]
fn table_wm(doc: &BaseDocument, table_root_node_id: NodeId) -> WritingMode {
    #[cfg(feature = "writing-mode")]
    {
        if doc.try_root_element().map(|root| root.id) == Some(table_root_node_id) {
            doc.root_layout_wm(table_root_node_id)
        } else {
            doc.nodes[table_root_node_id].writing_mode()
        }
    }
    #[cfg(not(feature = "writing-mode"))]
    {
        WritingMode::empty()
    }
}

/// Convert a table part's style into the table's writing mode
fn table_taffy_style(style: &ComputedValues, table_wm: WritingMode) -> taffy::Style<Atom> {
    stylo_taffy::to_taffy_style_in(style, table_wm)
}

fn side_width(width: app_units::Au, style: BorderStyle) -> f32 {
    if style.none_or_hidden() {
        0.0
    } else {
        width.to_f32_px()
    }
}

/// Build a `calc(<percent> + <length>)` track sizing function. The calc value is
/// boxed and stored in `calc_values` so that the raw pointer Taffy holds stays valid.
fn percent_plus_length(
    calc_values: &mut Vec<LengthPercentage>,
    percent: f32,
    length: f32,
) -> TrackSizingFunction {
    let node = CalcNode::Sum(
        vec![
            CalcNode::Leaf(ComputedLeaf::Percentage(CalcPercentageLeaf::new(
                percent,
                Optional::Some(NumericBaseType::Length),
            ))),
            CalcNode::Leaf(ComputedLeaf::Length(Length::new(length))),
        ]
        .into(),
    );
    let value = LengthPercentage::new_calc(node, AllowedNumericType::NonNegative);
    let dim = match value.unpack() {
        UnpackedLengthPercentage::Calc(calc) => {
            let ptr = calc as *const CalcLengthPercentage as *const ();
            // SAFETY: the pointer targets the heap allocation owned by `value`, which
            // is kept alive by `calc_values` for as long as the TableContext exists.
            unsafe {
                taffy::Dimension::from_raw(taffy::CompactLength::calc(CalcHandle::from_ptr(ptr)))
            }
        }
        UnpackedLengthPercentage::Length(len) => style_helpers::length(len.px()),
        UnpackedLengthPercentage::Percentage(p) => style_helpers::percent(p.0),
    };
    calc_values.push(value);
    dim.into()
}

pub(crate) fn build_table_context(
    doc: &mut BaseDocument,
    table_root_node_id: NodeId,
) -> (TableContext, Vec<NodeId>, Vec<NodeId>) {
    let mut cells: Vec<TableCell> = Vec::new();
    let mut oof_children: Vec<(NodeId, taffy::Position)> = Vec::new();
    let mut rows: Vec<TableRow> = Vec::new();
    let mut row = 0u16;
    let mut cursor = ColumnCursor::default();

    let wm = table_wm(doc, table_root_node_id);
    let root_node = &mut doc.nodes[table_root_node_id];

    let children = std::mem::take(&mut root_node.children);

    let Some(stylo_styles) = root_node.primary_styles() else {
        panic!("Ignoring table because it has no styles");
    };

    let mut style = table_taffy_style(&stylo_styles, wm);
    style.item_is_table = true;
    // WAFTMAIL: a table's `height` is only its least height: rows, border spacing and borders
    // that need more make it taller (CSS 2.1 §17.5.3; WebKit's `RenderTable`). Given to the grid
    // as its height, it cut the content off instead: a bar chart of 24px cells with 1px
    // spacing in `<table height="24">` was 24px tall, not 26px, and `height="10"` 10px.
    if !style.size.height.is_auto() {
        let height = style.size.height.into_raw();
        let min = style.min_size.height.into_raw();
        style.min_size.height = if min.is_auto() {
            // SAFETY: a `Dimension`'s tags (length, percentage, auto, calc) are those of a
            // `LengthPercentageAuto`, whose representation is the same `CompactLength`.
            unsafe { taffy::LengthPercentageAuto::from_raw(height) }
        } else if height.tag() == taffy::CompactLength::LENGTH_TAG
            && min.tag() == taffy::CompactLength::LENGTH_TAG
        {
            taffy::LengthPercentageAuto::length(height.value().max(min.value()))
        } else {
            style.min_size.height
        };
        style.size.height = style_helpers::auto();
    }
    // Use `dense` row-flow so that each cell scans the row from its
    // leftmost column for the first free track. Without `dense`,
    // `place_definite_secondary_axis_item` keeps a per-item secondary
    // cursor across rows, which means cells in later rows do not
    // backfill columns freed up by rowspan cells from earlier rows.
    style.grid_auto_flow = taffy::GridAutoFlow::RowDense;
    style.grid_auto_columns = Vec::new();
    style.grid_auto_rows = Vec::new();
    // WAFTMAIL: a `rowspan` cell taller than its rows grows its last row only, as in WebKit
    // (`RenderTableSection::calcRowLogicalHeight`), rather than all of them as a grid would.
    style.table_row_spans = true;

    // The fixed table layout algorithm only applies when the table has a non-auto width
    let is_fixed = match stylo_styles.clone_table_layout() {
        TableLayout::Fixed => !style.size.width.is_auto(),
        TableLayout::Auto => false,
    };

    let border_collapse = stylo_styles.clone_border_collapse();
    let border_spacing = stylo_styles.clone_border_spacing().0;
    // WAFTMAIL: in 1/64px layout units cut toward zero, as WebKit keeps it (`0.37em` at 13px is
    // 4.796875px, not 4.81px)
    let (spacing_width, spacing_height) = (
        stylo_taffy::convert::layout_unit(border_spacing.width.px()),
        stylo_taffy::convert::layout_unit(border_spacing.height.px()),
    );

    drop(stylo_styles);
    // WAFTMAIL: the anonymous rows and cells wrapping children that aren't table parts, which
    // the table root owns
    let mut anonymous: Vec<NodeId> = Vec::new();
    let parts = table_parts(
        doc,
        table_root_node_id,
        &children,
        TableParent::Table,
        &mut anonymous,
    );
    let is_html_table = doc.nodes[table_root_node_id]
        .element_data()
        .is_some_and(|element| element.name.local == local_name!("table"));

    let mut columns: Vec<TableColumn> = Vec::new();
    let mut column_sizes: Vec<taffy::TrackSizingFunction> = Vec::new();
    for child_id in children.iter().copied() {
        collect_columns(doc, child_id, wm, &mut columns, &mut column_sizes);
    }
    // WAFTMAIL: the `<col>` widths as the automatic table layout algorithm sees them
    let col_specs: Vec<WidthSpec> = column_sizes.iter().map(track_width_spec).collect();
    // Percentage column widths only take effect in the fixed table layout algorithm
    if !is_fixed {
        for column in column_sizes.iter_mut() {
            if column.max.into_raw().tag() == taffy::CompactLength::PERCENT_TAG {
                *column = style_helpers::auto();
            }
        }
    }
    let mut first_cell_border: Option<ServoArc<Border>> = None;
    // Percentage widths set on first-row cells: (column index, percentage, padding + border)
    let mut percent_columns: Vec<(u16, f32, f32)> = Vec::new();
    let mut calc_values: Vec<LengthPercentage> = Vec::new();
    // Header row groups are laid out before other rows, and footer row groups after
    let row_group_order = |doc: &BaseDocument, child_id: NodeId| -> u8 {
        let display = doc.nodes[child_id]
            .primary_styles()
            .map(|s| s.clone_display());
        match display.map(|d| d.inside()) {
            Some(DisplayInside::TableHeaderGroup) => 0,
            Some(DisplayInside::TableFooterGroup) => 2,
            _ => 1,
        }
    };
    // WAFTMAIL: captions are laid out apart from the grid (see `place_captions`)
    let captions: Vec<NodeId> = parts
        .iter()
        .copied()
        .filter(|child_id| is_table_caption(doc, *child_id))
        .collect();
    for order in 0..3 {
        for child_id in parts.iter().copied() {
            if row_group_order(doc, child_id) != order || captions.contains(&child_id) {
                continue;
            }
            collect_table_cells(
                doc,
                child_id,
                wm,
                is_fixed,
                border_collapse,
                &mut row,
                &mut cursor,
                &mut cells,
                &mut oof_children,
                &mut rows,
                &mut column_sizes,
                &mut first_cell_border,
                &mut percent_columns,
                &mut anonymous,
            );
        }
    }
    clamp_rowspans(&mut cells, &rows);
    let remaining_column = if is_fixed {
        style_helpers::minmax(style_helpers::length(0.0), style_helpers::fr(1.0))
    } else {
        style_helpers::auto()
    };
    // Trailing `<col>` columns which contain no cells and have no definite width
    // (i.e. would be zero-width) are dropped, so they don't add border-spacing.
    while column_sizes.len() > cursor.num_columns as usize
        && column_sizes
            .last()
            .is_some_and(|c| c.min.into_raw().tag() == taffy::CompactLength::AUTO_TAG)
    {
        column_sizes.pop();
        columns.pop();
    }
    // WAFTMAIL: the automatic table layout algorithm ignores `<col>` elements beyond the
    // columns that contain cells (as WebKit does)
    if !is_fixed && column_sizes.len() > cursor.num_columns as usize {
        column_sizes.truncate(cursor.num_columns as usize);
    }
    let num_columns = cursor.num_columns.max(column_sizes.len() as u16);
    column_sizes.resize(num_columns as usize, remaining_column);

    // WAFTMAIL: WebKit's collapsing border model, resolved before the column widths that
    // depend on it. A cell's own `content-box` width adds the borders it lays out with,
    // which in this model are the halves of its collapsed borders, not its own borders
    // (`RenderTableCell::borderLeft` in `adjustBorderBoxLogicalWidthForBoxSizing`):
    // `<td width="90">` with 1px borders and 5px padding is 101px wide, not 102px, in both
    // table layout algorithms.
    let collapsed = (border_collapse == BorderCollapse::Collapse).then(|| {
        resolve_collapsed_borders(
            doc,
            table_root_node_id,
            &cells,
            &rows,
            &columns,
            num_columns as usize,
        )
    });
    if let Some((borders, _)) = &collapsed {
        for (cell, borders) in cells.iter_mut().zip(borders) {
            if let (WidthSpec::Fixed(width), Some(own)) = (cell.width, cell.width_border) {
                let width = width - own + borders.halves.left + borders.halves.right;
                cell.width = WidthSpec::Fixed(width);
                if cell.sized_column {
                    if let Some(column) = column_sizes.get_mut(cell.column as usize) {
                        *column = style_helpers::length(width);
                    }
                }
            }
        }
    }
    let eff_column_widths = if is_fixed {
        Vec::new()
    } else {
        resolve_effective_columns(&mut cells, &col_specs, num_columns, &mut column_sizes)
    };
    if is_fixed {
        // In the fixed table layout algorithm, percentage column widths resolve against
        // the table's content width minus the horizontal border-spacing between columns,
        // whereas Taffy resolves percentage tracks against the container's inner width
        // (from which only the outer border-spacing has been removed via padding). Fold
        // the inner border-spacing into the percentage using `calc(N% - N * spacing)`.
        let spacing_x = match border_collapse {
            BorderCollapse::Separate => spacing_width,
            BorderCollapse::Collapse => 0.0,
        };
        let inner_spacing = spacing_x * num_columns.saturating_sub(1) as f32;
        let mut percent_track = |percent: f32, extra: f32| -> TrackSizingFunction {
            let extra = extra - percent * inner_spacing;
            if extra == 0.0 {
                style_helpers::percent(percent)
            } else {
                percent_plus_length(&mut calc_values, percent, extra)
            }
        };

        for column in column_sizes.iter_mut() {
            if column.max.is_auto() {
                *column = remaining_column;
            } else if column.max.into_raw().tag() == taffy::CompactLength::PERCENT_TAG {
                *column = percent_track(column.max.into_raw().value(), 0.0);
            }
        }

        // Percentage widths on cells apply to the cell's content box, so the
        // cell's horizontal padding and border must be added to the column width.
        for (col_idx, percent, extra) in percent_columns {
            if let Some(column) = column_sizes.get_mut(col_idx as usize) {
                *column = percent_track(percent, extra);
            }
        }
    }

    // WAFTMAIL: the widths of the fixed columns, which a table laid out with the fixed
    // algorithm grows to fit (below)
    let fixed_columns_width: f32 = column_sizes
        .iter()
        .map(|column| column.max.into_raw())
        .filter(|max| max.tag() == taffy::CompactLength::LENGTH_TAG)
        .map(|max| max.value())
        .sum();
    style.grid_template_columns = column_sizes.into_iter().map(|dim| dim.into()).collect();
    // A row's `height` is a minimum: the row grows to fit the content of its cells.
    // Excess table height is distributed to unconstrained rows (via the stretching of
    // `auto` tracks) if there are any, and to all rows otherwise. So constrained rows
    // use a `max-content` (rather than `auto`) maximum when there are unconstrained rows.
    let has_unconstrained_rows = rows.iter().any(|row| !row.is_constrained);
    style.grid_template_rows = rows
        .iter()
        .map(|row| {
            let min = match row.height {
                Some(height) => style_helpers::length(height),
                None => style_helpers::auto(),
            };
            let max = if row.is_constrained && has_unconstrained_rows {
                style_helpers::max_content()
            } else {
                style_helpers::auto()
            };
            style_helpers::minmax(min, max)
        })
        .collect();

    style.gap = match border_collapse {
        BorderCollapse::Separate => {
            // In the separated borders model, `border-spacing` also applies between
            // the table border and the outermost cells, in addition to between cells.
            let spacing_x = spacing_width;
            let spacing_y = spacing_height;
            let padding = style.padding.resolve_or_zero(None, resolve_calc_value);
            style.padding = taffy::Rect {
                left: style_helpers::length(padding.left + spacing_x),
                right: style_helpers::length(padding.right + spacing_x),
                top: style_helpers::length(padding.top + spacing_y),
                bottom: style_helpers::length(padding.bottom + spacing_y),
            };
            taffy::Size {
                width: style_helpers::length(spacing_x),
                height: style_helpers::length(spacing_y),
            }
        }
        // WAFTMAIL: in the collapsing border model the cells are not separated: each
        // cell (and the table) lays out with half of the borders it shares (see below)
        BorderCollapse::Collapse => taffy::Size::ZERO.map(style_helpers::length),
    };

    // WAFTMAIL: WebKit's collapsing border model
    let collapsed_borders = if let Some((borders, table_border)) = collapsed {
        style.border = table_border.map(style_helpers::length);
        // Table padding does not apply in the collapsing border model
        style.padding = taffy::Rect::ZERO.map(style_helpers::length);
        for (cell, borders) in cells.iter_mut().zip(&borders) {
            cell.style.border = borders.halves.map(style_helpers::length);
            if let Some(element) = doc.nodes[cell.node_id].element_data_mut() {
                element.collapsed_border = Some(borders.halves);
            }
        }
        if let Some(element) = doc.nodes[table_root_node_id].element_data_mut() {
            element.collapsed_border = Some(table_border);
        }
        borders
    } else {
        for cell in &cells {
            if let Some(element) = doc.nodes[cell.node_id].element_data_mut() {
                element.collapsed_border = None;
            }
        }
        if let Some(element) = doc.nodes[table_root_node_id].element_data_mut() {
            element.collapsed_border = None;
        }
        Vec::new()
    };

    // WAFTMAIL: with the fixed table layout algorithm a table is at least as wide as its
    // fixed columns, its cell spacing, padding and borders (WebKit's
    // `FixedTableLayout::computeIntrinsicLogicalWidths` and `RenderTable::updateLogicalWidth`):
    // three `<td width="90">` columns of 102px in a 300px table make it 308px wide.
    // A grid kept the specified width and let the columns overflow it.
    if is_fixed && fixed_columns_width > 0.0 {
        let padding = style.padding.resolve_or_zero(None, resolve_calc_value);
        let border = style.border.resolve_or_zero(None, resolve_calc_value);
        let gaps = style.gap.width.into_raw().value() * (num_columns as f32 - 1.0).max(0.0);
        let least = fixed_columns_width
            + gaps
            + padding.left
            + padding.right
            + border.left
            + border.right;
        let min = style.min_size.width.into_raw();
        if min.is_auto() || min.tag() == taffy::CompactLength::LENGTH_TAG {
            let current = if min.is_auto() { 0.0 } else { min.value() };
            style.min_size.width = taffy::LengthPercentageAuto::length(current.max(least));
        }
    }

    let layout_children = cells
        .iter()
        .map(|cell| cell.node_id)
        .chain(oof_children.iter().map(|(node_id, _)| *node_id))
        .chain(captions.iter().copied())
        .collect();
    let root_node = &mut doc.nodes[table_root_node_id];
    root_node.children = children;

    (
        TableContext {
            style,
            cells,
            oof_children,
            rows,
            columns,
            computed_grid_info: AtomicRefCell::new(None),
            border_collapse,
            border_style: first_cell_border,
            calc_values,
            is_fixed,
            is_html_table,
            eff_column_widths,
            collapsed_borders,
            captions,
        },
        layout_children,
        anonymous,
    )
}

/// WAFTMAIL: a border candidate in the collapsed border conflict resolution
#[derive(Clone, Copy)]
struct BorderCandidate {
    side: CollapsedSide,
    /// cell > row > row group > column > column group > table
    precedence: u8,
}

#[derive(Clone, Copy)]
enum Edge {
    Top,
    Right,
    Bottom,
    Left,
}

fn border_candidate(
    doc: &BaseDocument,
    node_id: NodeId,
    edge: Edge,
    precedence: u8,
) -> Option<BorderCandidate> {
    let style = doc.nodes[node_id].primary_styles()?;
    let border = style.get_border();
    let (width, border_style, color) = match edge {
        Edge::Top => (border.border_top_width.0, border.border_top_style, &border.border_top_color),
        Edge::Right => (
            border.border_right_width.0,
            border.border_right_style,
            &border.border_right_color,
        ),
        Edge::Bottom => (
            border.border_bottom_width.0,
            border.border_bottom_style,
            &border.border_bottom_color,
        ),
        Edge::Left => (border.border_left_width.0, border.border_left_style, &border.border_left_color),
    };
    let current_color = style.clone_color();
    Some(BorderCandidate {
        side: CollapsedSide {
            width: width.to_f32_px(),
            style: border_style,
            color: color.resolve_to_absolute(&current_color),
        },
        precedence,
    })
}

/// CSS 2.1 §17.6.2.1 style precedence: double > solid > dashed > dotted > ridge >
/// outset > groove > inset
fn style_rank(style: BorderStyle) -> u8 {
    match style {
        BorderStyle::Double => 8,
        BorderStyle::Solid => 7,
        BorderStyle::Dashed => 6,
        BorderStyle::Dotted => 5,
        BorderStyle::Ridge => 4,
        BorderStyle::Outset => 3,
        BorderStyle::Groove => 2,
        BorderStyle::Inset => 1,
        _ => 0,
    }
}

/// Resolve a border conflict. Earlier candidates win ties (the cell to the left or
/// above is listed first).
fn resolve_conflict(candidates: &[Option<BorderCandidate>]) -> CollapsedSide {
    let none = CollapsedSide {
        width: 0.0,
        style: BorderStyle::None,
        color: AbsoluteColor::TRANSPARENT_BLACK,
    };
    if candidates
        .iter()
        .flatten()
        .any(|c| c.side.style == BorderStyle::Hidden)
    {
        return CollapsedSide {
            style: BorderStyle::Hidden,
            ..none
        };
    }
    let mut best: Option<BorderCandidate> = None;
    for candidate in candidates.iter().flatten() {
        if candidate.side.style == BorderStyle::None {
            continue;
        }
        best = match best {
            None => Some(*candidate),
            Some(current) => {
                let (a, b) = (candidate.side, current.side);
                let better = a.width > b.width
                    || (a.width == b.width
                        && (style_rank(a.style) > style_rank(b.style)
                            || (style_rank(a.style) == style_rank(b.style)
                                && candidate.precedence > current.precedence)));
                Some(if better { *candidate } else { current })
            }
        };
    }
    best.map(|c| c.side).unwrap_or(none)
}

/// WAFTMAIL: a cell spans rows of its own row group only. A `rowspan` reaching past the group's
/// last row (`thead`, `tbody`, `tfoot`, or the rows directly in the table between them) stops
/// there, as in WebKit and the HTML table model, so that it neither grows rows that don't exist
/// nor takes columns in the next group's rows.
fn clamp_rowspans(cells: &mut [TableCell], rows: &[TableRow]) {
    let mut group_end = vec![0u16; rows.len()];
    let mut end = rows.len();
    for index in (0..rows.len()).rev() {
        if index + 1 < rows.len() && rows[index + 1].group != rows[index].group {
            end = index + 1;
        }
        group_end[index] = end as u16;
    }
    for cell in cells {
        let Some(&end) = group_end.get(cell.row as usize) else {
            continue;
        };
        let rows_left = end.saturating_sub(cell.row).max(1);
        if cell.rowspan > rows_left {
            cell.rowspan = rows_left;
            cell.style.grid_row.end = style_helpers::span(rows_left);
        }
    }
}

/// WebKit's `CollapsedBorderValue::adjustedCollapsedBorderWidth`: the half of a
/// collapsed border on one side of an edge, floored to device pixels
fn collapsed_half(width: f32, round_up: bool, scale: f32) -> f32 {
    let half = (width + if round_up { 1.0 / scale } else { 0.0 }) / 2.0;
    (half * scale).floor() / scale
}

/// WAFTMAIL: resolve the collapsed borders of every cell and the table's own (outer
/// half) border widths, following WebKit's `RenderTableCell::computeCollapsed*Border`
/// and `RenderTable::calcBorder*`.
fn resolve_collapsed_borders(
    doc: &BaseDocument,
    table_id: NodeId,
    cells: &[TableCell],
    rows: &[TableRow],
    columns: &[TableColumn],
    num_columns: usize,
) -> (Vec<CollapsedCellBorders>, taffy::Rect<f32>) {
    const CELL: u8 = 5;
    const ROW: u8 = 4;
    const ROW_GROUP: u8 = 3;
    const COLUMN: u8 = 2;
    const COLUMN_GROUP: u8 = 1;
    const TABLE: u8 = 0;

    // WAFTMAIL: floored to the device pixels layout snaps to (`layout_device_scale`)
    let scale = (doc.viewport.scale() * doc.layout_device_scale).max(1.0);
    let num_rows = rows.len();
    let num_columns = num_columns.max(1);
    // Which cell occupies each (row, column) slot
    let mut slots: Vec<Option<usize>> = vec![None; num_rows * num_columns];
    for (index, cell) in cells.iter().enumerate() {
        let row_end = (cell.row as usize + cell.rowspan.max(1) as usize).min(num_rows);
        let col_end = (cell.column as usize + cell.colspan.max(1) as usize).min(num_columns);
        for row in cell.row as usize..row_end {
            for col in cell.column as usize..col_end {
                let slot = &mut slots[row * num_columns + col];
                if slot.is_none() {
                    *slot = Some(index);
                }
            }
        }
    }
    let slot = |row: usize, col: usize| -> Option<usize> {
        if row < num_rows && col < num_columns {
            slots[row * num_columns + col]
        } else {
            None
        }
    };
    let cand = |node: Option<NodeId>, edge: Edge, precedence: u8| {
        node.and_then(|node| border_candidate(doc, node, edge, precedence))
    };
    let row_node = |row: usize| rows.get(row).map(|r| r.node_id);
    let group_node = |row: usize| rows.get(row).and_then(|r| r.group);
    let col_node = |col: usize| columns.get(col).map(|c| c.node_id);
    let colgroup_node = |col: usize| columns.get(col).and_then(|c| c.group);
    let table = Some(table_id);

    let mut result = Vec::with_capacity(cells.len());
    for cell in cells {
        let me = Some(cell.node_id);
        let row = cell.row as usize;
        let col = cell.column as usize;
        let last_row = (row + cell.rowspan.max(1) as usize).min(num_rows.max(1)) - 1;
        let end_col = (col + cell.colspan.max(1) as usize).min(num_columns);

        let left = match col.checked_sub(1).and_then(|c| slot(row, c)) {
            Some(neighbour) => resolve_conflict(&[
                cand(Some(cells[neighbour].node_id), Edge::Right, CELL),
                cand(me, Edge::Left, CELL),
                cand(col_node(col - 1), Edge::Right, COLUMN),
                cand(col_node(col), Edge::Left, COLUMN),
            ]),
            None => resolve_conflict(&[
                cand(me, Edge::Left, CELL),
                cand(row_node(row), Edge::Left, ROW),
                cand(group_node(row), Edge::Left, ROW_GROUP),
                cand(col_node(col), Edge::Left, COLUMN),
                cand(colgroup_node(col), Edge::Left, COLUMN_GROUP),
                if col == 0 { cand(table, Edge::Left, TABLE) } else { None },
            ]),
        };
        let right_neighbour = slot(row, end_col);
        let right = match right_neighbour {
            Some(neighbour) => resolve_conflict(&[
                cand(me, Edge::Right, CELL),
                cand(Some(cells[neighbour].node_id), Edge::Left, CELL),
                cand(col_node(end_col - 1), Edge::Right, COLUMN),
                cand(col_node(end_col), Edge::Left, COLUMN),
            ]),
            None => resolve_conflict(&[
                cand(me, Edge::Right, CELL),
                cand(row_node(row), Edge::Right, ROW),
                cand(group_node(row), Edge::Right, ROW_GROUP),
                cand(col_node(end_col - 1), Edge::Right, COLUMN),
                cand(colgroup_node(end_col - 1), Edge::Right, COLUMN_GROUP),
                if end_col >= num_columns { cand(table, Edge::Right, TABLE) } else { None },
            ]),
        };
        let top = match row.checked_sub(1) {
            Some(above_row) => {
                let group_changes = group_node(above_row) != group_node(row);
                resolve_conflict(&[
                    slot(above_row, col).and_then(|n| cand(Some(cells[n].node_id), Edge::Bottom, CELL)),
                    cand(me, Edge::Top, CELL),
                    cand(row_node(above_row), Edge::Bottom, ROW),
                    cand(row_node(row), Edge::Top, ROW),
                    if group_changes { cand(group_node(above_row), Edge::Bottom, ROW_GROUP) } else { None },
                    if group_changes { cand(group_node(row), Edge::Top, ROW_GROUP) } else { None },
                ])
            }
            None => resolve_conflict(&[
                cand(me, Edge::Top, CELL),
                cand(row_node(row), Edge::Top, ROW),
                cand(group_node(row), Edge::Top, ROW_GROUP),
                cand(col_node(col), Edge::Top, COLUMN),
                cand(colgroup_node(col), Edge::Top, COLUMN_GROUP),
                cand(table, Edge::Top, TABLE),
            ]),
        };
        let below_neighbour = slot(last_row + 1, col);
        let bottom = if last_row + 1 < num_rows {
            let group_changes = group_node(last_row) != group_node(last_row + 1);
            resolve_conflict(&[
                cand(me, Edge::Bottom, CELL),
                below_neighbour.and_then(|n| cand(Some(cells[n].node_id), Edge::Top, CELL)),
                cand(row_node(last_row), Edge::Bottom, ROW),
                cand(row_node(last_row + 1), Edge::Top, ROW),
                if group_changes { cand(group_node(last_row), Edge::Bottom, ROW_GROUP) } else { None },
                if group_changes { cand(group_node(last_row + 1), Edge::Top, ROW_GROUP) } else { None },
            ])
        } else {
            resolve_conflict(&[
                cand(me, Edge::Bottom, CELL),
                cand(row_node(last_row), Edge::Bottom, ROW),
                cand(group_node(last_row), Edge::Bottom, ROW_GROUP),
                cand(col_node(col), Edge::Bottom, COLUMN),
                cand(colgroup_node(col), Edge::Bottom, COLUMN_GROUP),
                cand(table, Edge::Bottom, TABLE),
            ])
        };

        let width = |side: &CollapsedSide| if side.style.none_or_hidden() { 0.0 } else { side.width };
        result.push(CollapsedCellBorders {
            halves: taffy::Rect {
                left: collapsed_half(width(&left), true, scale),
                right: collapsed_half(width(&right), false, scale),
                top: collapsed_half(width(&top), true, scale),
                bottom: collapsed_half(width(&bottom), false, scale),
            },
            top,
            right,
            bottom,
            left,
            paint_right: right_neighbour.is_none(),
            paint_bottom: below_neighbour.is_none(),
        });
    }

    // The table's own border is the outer half of the borders of its first row
    // (`RenderTable::calcBorderStart` etc.)
    let width = |side: &CollapsedSide| if side.style.none_or_hidden() { 0.0 } else { side.width };
    let first_cell = slot(0, 0);
    let last_cell = (0..num_columns).rev().find_map(|c| slot(0, c));
    let left = first_cell.map(|i| width(&result[i].left)).unwrap_or(0.0);
    let right = last_cell.map(|i| width(&result[i].right)).unwrap_or(0.0);
    let top = (0..num_columns)
        .filter_map(|c| slot(0, c))
        .map(|i| width(&result[i].top))
        .fold(0.0, f32::max);
    let last_row = num_rows.saturating_sub(1);
    let bottom = (0..num_columns)
        .filter_map(|c| slot(last_row, c))
        .map(|i| width(&result[i].bottom))
        .fold(0.0, f32::max);
    let table_border = taffy::Rect {
        left: collapsed_half(left, false, scale),
        right: collapsed_half(right, true, scale),
        top: collapsed_half(top, false, scale),
        bottom: collapsed_half(bottom, true, scale),
    };
    (result, table_border)
}

/// WAFTMAIL: the width a `<col>` track gives its column in the automatic table layout
fn track_width_spec(track: &TrackSizingFunction) -> WidthSpec {
    let max = track.max.into_raw();
    match max.tag() {
        taffy::CompactLength::LENGTH_TAG => WidthSpec::Fixed(max.value()),
        taffy::CompactLength::PERCENT_TAG => WidthSpec::Percent(max.value() * 100.0),
        _ => WidthSpec::Auto,
    }
}

/// WAFTMAIL: Like WebKit, merge columns that no cell starts or ends at into a single
/// "effective" column, so that a `colspan` reaching past the other rows' cells does not
/// create empty columns (each of which would add border-spacing). Records each cell's
/// effective position and resolves its width from its `<col>`s when it has none of its
/// own. Returns the `<col>` width of each effective column.
fn resolve_effective_columns(
    cells: &mut [TableCell],
    col_specs: &[WidthSpec],
    num_columns: u16,
    column_sizes: &mut Vec<TrackSizingFunction>,
) -> Vec<WidthSpec> {
    let n = num_columns as usize;
    let mut boundary = vec![false; n + 1];
    boundary[0] = true;
    boundary[n] = true;
    for cell in cells.iter() {
        let start = (cell.column as usize).min(n);
        let end = (cell.column as usize + cell.colspan.max(1) as usize).min(n);
        boundary[start] = true;
        boundary[end] = true;
    }
    // The effective column each real column belongs to
    let mut eff_of = vec![0u16; n + 1];
    let mut eff = 0u16;
    for col in 0..=n {
        if col > 0 && boundary[col] {
            eff += 1;
        }
        eff_of[col] = eff;
    }
    let eff_count = eff as usize;
    let mut eff_spans = vec![0usize; eff_count];
    for col in 0..n {
        eff_spans[eff_of[col] as usize] += 1;
    }

    for cell in cells.iter_mut() {
        let start = (cell.column as usize).min(n);
        let end = (cell.column as usize + cell.colspan.max(1) as usize).min(n);
        cell.eff_column = eff_of[start];
        cell.eff_span = (eff_of[end] - eff_of[start]).max(1);

        // A cell without a width of its own takes the width of its `<col>`s: the
        // percentage of a single column, or the sum of the columns' lengths
        if cell.width == WidthSpec::Auto && start < col_specs.len() {
            let mut sum = 0.0;
            let mut result = WidthSpec::Auto;
            for col in start..end {
                match col_specs.get(col) {
                    Some(WidthSpec::Fixed(w)) => {
                        sum += w;
                        result = WidthSpec::Fixed(sum);
                    }
                    Some(spec @ WidthSpec::Percent(_)) if cell.colspan == 1 => {
                        result = *spec;
                        break;
                    }
                    Some(_) if col == start => {
                        result = WidthSpec::Auto;
                        break;
                    }
                    Some(_) => {
                        result = WidthSpec::Auto;
                        break;
                    }
                    None => break,
                }
            }
            cell.width = result;
        }
    }

    if eff_count < n {
        // Place the cells in the effective columns explicitly
        for cell in cells.iter_mut() {
            cell.style.grid_column = taffy::Line {
                start: style_helpers::line(cell.eff_column as i16 + 1),
                end: style_helpers::span(cell.eff_span),
            };
        }
        column_sizes.truncate(eff_count);
        column_sizes.resize(eff_count, style_helpers::auto());
    }

    (0..eff_count)
        .map(|eff| {
            let first = eff_of.iter().position(|&e| e as usize == eff).unwrap_or(0);
            if eff_spans[eff] == 1 {
                col_specs.get(first).copied().unwrap_or(WidthSpec::Auto)
            } else {
                WidthSpec::Auto
            }
        })
        .collect()
}

/// Collect `<col>` elements (and `display: table-column` elements) along with their
/// widths, which take precedence over cell widths in the fixed table layout algorithm.
/// Columns without a specified width are recorded as `auto`.
fn collect_columns(
    doc: &mut BaseDocument,
    node_id: NodeId,
    wm: WritingMode,
    columns: &mut Vec<TableColumn>,
    column_sizes: &mut Vec<TrackSizingFunction>,
) {
    let node = &doc.nodes[node_id];
    if !node.is_element() {
        return;
    }
    let Some(display) = node.display_style() else {
        return;
    };

    match display.inside() {
        DisplayInside::TableColumnGroup => {
            let first_column = columns.len();
            let children = std::mem::take(&mut doc.nodes[node_id].children);
            for child_id in children.iter().copied() {
                collect_columns(doc, child_id, wm, columns, column_sizes);
            }
            doc.nodes[node_id].children = children;
            for column in &mut columns[first_column..] {
                column.group.get_or_insert(node_id);
            }
        }
        DisplayInside::TableColumn => {
            let style = table_taffy_style(&node.primary_styles().unwrap(), wm);
            let span: u16 = node
                .attr(local_name!("span"))
                .and_then(|val| val.parse::<u16>().ok())
                .map(|v| v.max(1))
                .unwrap_or(1);
            let column: TrackSizingFunction = match style.size.width.tag() {
                taffy::CompactLength::LENGTH_TAG => {
                    // A definite `max-width` clamps the column width; a zero width is treated as auto
                    let mut width = style.size.width.value();
                    if style.max_size.width.into_raw().tag() == taffy::CompactLength::LENGTH_TAG {
                        width = width.min(style.max_size.width.into_raw().value());
                    }
                    if width > 0.0 {
                        style_helpers::length(width)
                    } else {
                        style_helpers::auto()
                    }
                }
                taffy::CompactLength::PERCENT_TAG => {
                    style_helpers::percent(style.size.width.value())
                }
                // Browsers treat calc() widths on columns as auto
                _ => style_helpers::auto(),
            };
            // A definite `min-width` on a column acts as a floor on its width
            let column = match style.min_size.width.into_raw().tag() {
                taffy::CompactLength::LENGTH_TAG if column.max.is_auto() => style_helpers::minmax(
                    style_helpers::length(style.min_size.width.into_raw().value()),
                    style_helpers::auto(),
                ),
                _ => column,
            };
            for _ in 0..span {
                columns.push(TableColumn {
                    node_id,
                    group: None,
                });
                column_sizes.push(column);
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_table_cells(
    doc: &mut BaseDocument,
    node_id: NodeId,
    wm: WritingMode,
    is_fixed: bool,
    border_collapse: BorderCollapse,
    row: &mut u16,
    cursor: &mut ColumnCursor,
    cells: &mut Vec<TableCell>,
    oof_children: &mut Vec<(NodeId, taffy::Position)>,
    rows: &mut Vec<TableRow>,
    columns: &mut Vec<TrackSizingFunction>,
    first_cell_border: &mut Option<ServoArc<Border>>,
    percent_columns: &mut Vec<(u16, f32, f32)>,
    anonymous: &mut Vec<NodeId>,
) {
    // WAFTMAIL: computed up front, while `doc` is not mutably borrowed
    let has_content = cell_has_content(doc, node_id);
    let node = &mut doc.nodes[node_id];

    // WAFTMAIL: anonymous rows and cells are table parts too
    if !node.is_element() && !node.is_anonymous() {
        return;
    }

    let Some(display) = node.display_style() else {
        #[cfg(feature = "tracing")]
        tracing::info!("Ignoring table descendent because it has no styles");
        return;
    };

    if display.outside() == DisplayOutside::None {
        node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
        return;
    }

    // Absolutely positioned boxes are out-of-flow: they are laid out by their containing
    // block rather than as part of the table grid.
    let position = node.primary_styles().unwrap().clone_position();
    if position.is_absolutely_positioned() {
        oof_children.push((node_id, stylo_taffy::convert::position(position)));
        return;
    }

    match display.inside() {
        DisplayInside::TableRowGroup
        | DisplayInside::TableHeaderGroup
        | DisplayInside::TableFooterGroup
        | DisplayInside::Contents => {
            let first_row = rows.len();
            let is_group = display.inside() != DisplayInside::Contents;
            if is_group {
                // WAFTMAIL: rows directly in the table before this group are a group of their own
                cursor.end_row_group();
            }
            let children = std::mem::take(&mut doc.nodes[node_id].children);
            let parts = table_parts(doc, node_id, &children, TableParent::RowGroup, anonymous);
            doc.nodes[node_id].children = children;
            for child_id in parts.iter().copied() {
                doc.nodes[child_id]
                    .remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
                collect_table_cells(
                    doc,
                    child_id,
                    wm,
                    is_fixed,
                    border_collapse,
                    row,
                    cursor,
                    cells,
                    oof_children,
                    rows,
                    columns,
                    first_cell_border,
                    percent_columns,
                    anonymous,
                );
            }
            if is_group {
                for row in &mut rows[first_row..] {
                    row.group.get_or_insert(node_id);
                }
                cursor.end_row_group();
            }
        }
        DisplayInside::TableRow => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            *row += 1;
            cursor.start_row();

            let height = node.primary_styles().and_then(|style| {
                let height = stylo_taffy::convert::dimension(style.get_height());
                (height.tag() == taffy::CompactLength::LENGTH_TAG).then(|| height.value())
            });
            rows.push(TableRow {
                node_id,
                group: None,
                height,
                is_constrained: height.is_some(),
            });

            let children = std::mem::take(&mut doc.nodes[node_id].children);
            let parts = table_parts(doc, node_id, &children, TableParent::Row, anonymous);
            doc.nodes[node_id].children = children;
            for child_id in parts.iter().copied() {
                collect_table_cells(
                    doc,
                    child_id,
                    wm,
                    is_fixed,
                    border_collapse,
                    row,
                    cursor,
                    cells,
                    oof_children,
                    rows,
                    columns,
                    first_cell_border,
                    percent_columns,
                    anonymous,
                );
            }
        }
        DisplayInside::TableCell => {
            // node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            let stylo_style = &node.primary_styles().unwrap();
            let colspan: u16 = node
                .attr(local_name!("colspan"))
                .and_then(|val| val.parse().ok())
                .unwrap_or(1);
            let rowspan: u16 = node
                .attr(local_name!("rowspan"))
                .and_then(|val| val.parse::<u16>().ok())
                .map(|v| v.clamp(1, 65534))
                .unwrap_or(1);
            let mut style = table_taffy_style(stylo_style, wm);
            let col = cursor.next_free();

            // WAFTMAIL: the inputs of the automatic table layout algorithm
            let mut width_border = None;
            let cell_width = match style.size.width.tag() {
                taffy::CompactLength::LENGTH_TAG => {
                    let len = style.size.width.value();
                    let extra = match style.box_sizing {
                        taffy::BoxSizing::ContentBox => {
                            let padding = style.padding.resolve_or_zero(None, resolve_calc_value);
                            let border = style.border.resolve_or_zero(None, resolve_calc_value);
                            width_border = Some(border.left + border.right);
                            padding.left + padding.right + border.left + border.right
                        }
                        taffy::BoxSizing::BorderBox => 0.0,
                    };
                    if len > 0.0 {
                        WidthSpec::Fixed(len + extra)
                    } else {
                        width_border = None;
                        WidthSpec::Auto
                    }
                }
                taffy::CompactLength::PERCENT_TAG => WidthSpec::Percent(style.size.width.value() * 100.0),
                // calc() widths on cells are treated as auto
                _ => WidthSpec::Auto,
            };

            // In the collapsed borders model the borders are laid out as gutters between
            // the cells (see the table's `gap`) rather than as part of the cells
            if border_collapse == BorderCollapse::Collapse {
                style.border = taffy::Rect::ZERO.map(style_helpers::length);
            }

            if first_cell_border.is_none() {
                *first_cell_border = Some(stylo_style.clone_border());
            }

            // In the fixed table layout algorithm the widths of columns are not
            // affected by cell contents, so cells must not impose a min-content
            // floor on their tracks.
            if is_fixed {
                style.min_size.width = style_helpers::length(0.0);
            }

            // Column widths from `<col>` elements take precedence over cell widths
            let col_needs_width =
                (col as usize) >= columns.len() || columns[col as usize].max.is_auto();
            let mut sized_column = false;
            if *row == 1 && col_needs_width {
                let column: TrackSizingFunction = match style.size.width.tag() {
                    taffy::CompactLength::LENGTH_TAG => {
                        sized_column = true;
                        let len = style.size.width.value();
                        let padding = style.padding.resolve_or_zero(None, resolve_calc_value);
                        let border = style.border.resolve_or_zero(None, resolve_calc_value);
                        match style.box_sizing {
                            taffy::BoxSizing::ContentBox => style_helpers::length(
                                len + padding.left + padding.right + border.left + border.right,
                            ),
                            taffy::BoxSizing::BorderBox => style_helpers::length(len),
                        }
                    }
                    taffy::CompactLength::PERCENT_TAG => {
                        if is_fixed {
                            let extra = match style.box_sizing {
                                taffy::BoxSizing::ContentBox => {
                                    let padding =
                                        style.padding.resolve_or_zero(None, resolve_calc_value);
                                    let border =
                                        style.border.resolve_or_zero(None, resolve_calc_value);
                                    padding.left + padding.right + border.left + border.right
                                }
                                taffy::BoxSizing::BorderBox => 0.0,
                            };
                            // Resolved in `build_table_context` once the column count is known
                            percent_columns.push((col, style.size.width.value(), extra));
                            style_helpers::percent(style.size.width.value())
                        } else {
                            style_helpers::auto()
                        }
                    }
                    taffy::CompactLength::AUTO_TAG => style_helpers::auto(),
                    // Dimension values are always length, percentage, auto or calc(),
                    // so any other tag is a calc() value. Pass it through so that
                    // Taffy resolves it against the table's inner width.
                    _ => style.size.width.into(),
                };
                if (col as usize) < columns.len() {
                    if !column.max.is_auto() {
                        columns[col as usize] = column;
                    }
                } else {
                    columns.resize(col as usize, style_helpers::auto());
                    columns.push(column);
                }
            }

            // The margin properties do not apply to table-internal elements
            style.margin = taffy::Rect::ZERO.map(style_helpers::length);

            // Let Taffy auto-place the column. Combined with
            // `grid_auto_flow: RowDense` set on the table root, each cell
            // scans from the first track in its row for a free position,
            // which makes cells automatically skip columns occupied by
            // rowspan cells from earlier rows.
            style.grid_column = taffy::Line {
                start: style_helpers::auto(),
                end: style_helpers::span(colspan),
            };
            style.grid_row = taffy::Line {
                start: style_helpers::line(*row as i16),
                end: style_helpers::span(rowspan),
            };
            if rowspan == 1 && style.size.height.tag() == taffy::CompactLength::LENGTH_TAG {
                if let Some(row) = rows.last_mut() {
                    row.is_constrained = true;
                }
            }
            // WAFTMAIL: like WebKit (`RenderTableCell::logicalHeightForRowSizing`), a cell's
            // `height` is only the least height of its rows: a cell with more content grows
            // them, with its padding and border added for `box-sizing: content-box`. Neither
            // `min-height` nor `max-height` applies to a cell, and a percentage or calc()
            // height does not size the rows of a table of auto height, so those count as
            // `auto`. Left as a grid item's size, the height cut the cell to it and the row's
            // content overflowed into the rows below.
            style.min_size.height = match style.size.height.tag() {
                taffy::CompactLength::LENGTH_TAG => style_helpers::length(style.size.height.value()),
                _ => style_helpers::auto(),
            };
            style.size.height = style_helpers::auto();
            style.max_size.height = style_helpers::auto();

            style.size.width = style_helpers::auto();
            cells.push(TableCell {
                node_id,
                row: row.saturating_sub(1),
                column: col,
                style,
                colspan: colspan.max(1),
                rowspan,
                eff_column: col,
                eff_span: colspan.max(1),
                width: cell_width,
                width_border,
                sized_column,
                has_content,
            });

            cursor.place(colspan, rowspan);
        }
        DisplayInside::Flow
        | DisplayInside::FlowRoot
        | DisplayInside::Flex
        | DisplayInside::Grid
        | DisplayInside::GridLanes
        | DisplayInside::Ruby
        | DisplayInside::RubyBase
        | DisplayInside::RubyBaseContainer
        | DisplayInside::RubyText
        | DisplayInside::RubyTextContainer
        | DisplayInside::WebkitBox => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            // Probably a table caption: ignore
            // println!(
            //     "Warning: ignoring non-table typed descendent of table ({:?})",
            //     display.inside()
            // );
        }
        DisplayInside::TableColumnGroup | DisplayInside::TableColumn | DisplayInside::Table => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            //Ignore
        }
        DisplayInside::None => {
            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            // Ignore
        }
    }
}

/// WAFTMAIL: the table box whose children [`table_parts`] sorts out
#[derive(Clone, Copy, PartialEq, Eq)]
enum TableParent {
    Table,
    RowGroup,
    Row,
}

/// WAFTMAIL: the children of a table, row group or row as the table parts they lay out as.
/// A run of children that can't be in that box (anything but rows in a table or row group,
/// anything but cells in a row) is wrapped in one anonymous row or cell, as browsers do
/// (CSS 2.1 §17.2.1; WebKit's `RenderTreeBuilder::Table::findOrCreateParentForChild`).
/// `<td style="display: block">` is common in mail: signature generators draw dividers with
/// it, and responsive mail stacks its columns that way in narrow windows. It was dropped,
/// with all its content, as was a `display: table` child of a row and the children of a
/// `display: contents` one. The anonymous boxes are added to `anonymous`.
fn table_parts(
    doc: &mut BaseDocument,
    parent_id: NodeId,
    children: &[NodeId],
    parent: TableParent,
    anonymous: &mut Vec<NodeId>,
) -> Vec<NodeId> {
    let mut flat = Vec::with_capacity(children.len());
    flatten_table_children(doc, parent_id, children, &mut flat);
    let mut parts = Vec::with_capacity(flat.len());
    let mut run = Vec::new();
    for child_id in flat {
        if is_table_part_of(doc, child_id, parent) {
            if !run.is_empty() {
                let run = std::mem::take(&mut run);
                parts.push(wrap_table_run(doc, parent_id, parent, run, anonymous));
            }
            parts.push(child_id);
        } else {
            run.push(child_id);
        }
    }
    if !run.is_empty() {
        parts.push(wrap_table_run(doc, parent_id, parent, run, anonymous));
    }
    parts
}

/// WAFTMAIL: the children of a table part that make boxes, with those of `display: contents`
/// children in their place. Whitespace-only text makes no box in a table, row group or row
/// (WebKit's `RenderTreeUpdater::textRendererIsNeeded`), nor do comments; other text does,
/// in an anonymous cell. `display: none` children are left out, so they don't end a run of
/// children wrapped together, as are the forms that [`is_demoted_form`].
fn flatten_table_children(
    doc: &mut BaseDocument,
    parent_id: NodeId,
    children: &[NodeId],
    out: &mut Vec<NodeId>,
) {
    for child_id in children.iter().copied() {
        let node = &doc.nodes[child_id];
        if node.is_text_node() {
            if !node.is_collapsible_whitespace_node() {
                out.push(child_id);
            }
            continue;
        }
        if !node.is_element() {
            continue;
        }
        let Some(display) = node.primary_styles().map(|style| style.clone_display()) else {
            continue;
        };
        if display.is_contents() {
            let grandchildren = node.children.clone();
            flatten_table_children(doc, child_id, &grandchildren, out);
        } else if display.outside() == DisplayOutside::None || is_demoted_form(doc, parent_id, child_id)
        {
            doc.nodes[child_id].remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
        } else {
            out.push(child_id);
        }
    }
}

/// WAFTMAIL: whether a `<form>` is one the HTML parser put straight into a `<table>`,
/// `<tbody>` or `<tr>` (where it is left empty, its content going to the table), which makes
/// no box unless it is styled as a table part itself (WebKit's
/// `HTMLFormElement::rendererIsNeeded`). In a table with `cellspacing` it would otherwise
/// add an empty row and its spacing.
fn is_demoted_form(doc: &BaseDocument, parent_id: NodeId, child_id: NodeId) -> bool {
    let node = &doc.nodes[child_id];
    if !node.data.is_element_with_tag_name(&local_name!("form")) {
        return false;
    }
    let parent = &doc.nodes[parent_id];
    let Some(parent_display) = parent.primary_styles().map(|style| style.clone_display()) else {
        return false;
    };
    let is_in_table_part = match parent_display.inside() {
        DisplayInside::Table => parent.data.is_element_with_tag_name(&local_name!("table")),
        DisplayInside::TableRowGroup
        | DisplayInside::TableHeaderGroup
        | DisplayInside::TableFooterGroup => parent.data.is_element_with_tag_name(&local_name!("tbody")),
        DisplayInside::TableRow => parent.data.is_element_with_tag_name(&local_name!("tr")),
        _ => false,
    };
    let Some(display) = node.primary_styles().map(|style| style.clone_display()) else {
        return false;
    };
    let is_table_part = display.outside() == DisplayOutside::TableCaption
        || matches!(
            display.inside(),
            DisplayInside::Table
                | DisplayInside::TableRowGroup
                | DisplayInside::TableHeaderGroup
                | DisplayInside::TableFooterGroup
                | DisplayInside::TableRow
                | DisplayInside::TableColumnGroup
                | DisplayInside::TableColumn
                | DisplayInside::TableCell
        );
    is_in_table_part && !is_table_part
}

/// WAFTMAIL: whether `node_id` is a table caption
fn is_table_caption(doc: &BaseDocument, node_id: NodeId) -> bool {
    doc.nodes[node_id]
        .primary_styles()
        .is_some_and(|style| style.clone_display().outside() == DisplayOutside::TableCaption)
}

/// WAFTMAIL: whether `child_id` lays out as a child of `parent` itself rather than in an
/// anonymous row or cell. Columns and captions are left where they are. An absolutely
/// positioned child is wrapped too (it is blockified, so not a table part), which gives
/// it an empty column or row of its own, with its border spacing, as in WebKit.
fn is_table_part_of(doc: &BaseDocument, child_id: NodeId, parent: TableParent) -> bool {
    let node = &doc.nodes[child_id];
    let Some(style) = node.primary_styles() else {
        return false;
    };
    let display = style.clone_display();
    if display.outside() == DisplayOutside::TableCaption {
        return parent == TableParent::Table;
    }
    match display.inside() {
        DisplayInside::TableColumn | DisplayInside::TableColumnGroup => true,
        DisplayInside::TableCell => parent == TableParent::Row,
        DisplayInside::TableRow => parent != TableParent::Row,
        DisplayInside::TableRowGroup
        | DisplayInside::TableHeaderGroup
        | DisplayInside::TableFooterGroup => parent == TableParent::Table,
        _ => false,
    }
}

/// WAFTMAIL: an anonymous row (in a table or row group) or cell (in a row) holding `run`
fn wrap_table_run(
    doc: &mut BaseDocument,
    parent_id: NodeId,
    parent: TableParent,
    run: Vec<NodeId>,
    anonymous: &mut Vec<NodeId>,
) -> NodeId {
    use style::selector_parser::PseudoElement;
    let pseudo = match parent {
        TableParent::Row => PseudoElement::ServoAnonymousTableCell,
        TableParent::Table | TableParent::RowGroup => PseudoElement::ServoAnonymousTableRow,
    };
    let anon_id = crate::layout::construct::create_anonymous_node(doc, parent_id, pseudo);
    doc.nodes[anon_id].children = run.into_iter().collect();
    anonymous.push(anon_id);
    anon_id
}

/// WAFTMAIL: WebKit's test for whether a table cell counts as empty in the automatic
/// table layout algorithm: it has no rendered children, border, padding or background.
fn cell_has_content(doc: &BaseDocument, node_id: NodeId) -> bool {
    let node = &doc.nodes[node_id];
    let Some(style) = node.primary_styles() else {
        return false;
    };
    if style.clone_display().inside() != DisplayInside::TableCell {
        return false;
    }
    let has_children = node.children.iter().any(|&child_id| {
        let child = &doc.nodes[child_id];
        if child.is_element() {
            // WAFTMAIL: a `display: none` child makes no box, so leaves the cell empty
            return child
                .primary_styles()
                .is_none_or(|style| style.clone_display().outside() != DisplayOutside::None);
        }
        // Whitespace-only text does not generate a box at the start of a block
        child
            .text_data()
            .is_some_and(|text| text.content.chars().any(|c| !c.is_ascii_whitespace()))
    });
    if has_children {
        return true;
    }
    let border = style.get_border();
    let has_border = side_width(border.border_top_width.0, border.border_top_style) > 0.0
        || side_width(border.border_right_width.0, border.border_right_style) > 0.0
        || side_width(border.border_bottom_width.0, border.border_bottom_style) > 0.0
        || side_width(border.border_left_width.0, border.border_left_style) > 0.0;
    if has_border {
        return true;
    }
    let padding = style.get_padding();
    let is_zero = |p: &style::values::computed::NonNegativeLengthPercentage| {
        p.0.resolve(Length::new(100.0)).px() == 0.0
    };
    if !(is_zero(&padding.padding_top)
        && is_zero(&padding.padding_right)
        && is_zero(&padding.padding_bottom)
        && is_zero(&padding.padding_left))
    {
        return true;
    }
    let background = style.get_background();
    let current_color = style.clone_color();
    let color = background
        .background_color
        .resolve_to_absolute(&current_color);
    if color.alpha > 0.0 {
        return true;
    }
    background
        .background_image
        .0
        .iter()
        .any(|image| !matches!(image, style::values::computed::Image::None))
}

pub struct RangeIter(Range<usize>);

impl Iterator for RangeIter {
    type Item = taffy::NodeId;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(taffy::NodeId::from)
    }
}

/// WAFTMAIL: how a `width` value takes part in WebKit's table algorithms
#[derive(Clone, Copy, PartialEq)]
enum WidthKind {
    Auto,
    Percent,
    Other,
}

fn width_kind(style: &ComputedValues) -> WidthKind {
    let width = stylo_taffy::convert::dimension(&style.get_position().width);
    match width.tag() {
        taffy::CompactLength::AUTO_TAG => WidthKind::Auto,
        taffy::CompactLength::PERCENT_TAG => WidthKind::Percent,
        taffy::CompactLength::LENGTH_TAG => WidthKind::Other,
        // calc() counts as a percentage width
        _ => WidthKind::Percent,
    }
}

/// WAFTMAIL: WebKit's `shouldScaleColumns`. When a table whose width is not fixed sits
/// in a cell of a table that is itself auto-width, percentage columns must not bloat
/// the table's max-content width.
fn should_scale_columns(doc: &BaseDocument, table_id: NodeId) -> bool {
    let mut table = Some(table_id);
    while let Some(table_id) = table.take() {
        let node = &doc.nodes[table_id];
        let Some(style) = node.primary_styles() else {
            break;
        };
        if width_kind(&style) == WidthKind::Other || node.is_out_of_flow() {
            break;
        }
        drop(style);

        // Find the containing block, skipping auto-width blocks (but not cells)
        let mut cb = node.parent;
        let mut cell = None;
        while let Some(cb_id) = cb {
            let cb_node = &doc.nodes[cb_id];
            let Some(cb_style) = cb_node.primary_styles() else {
                // The document: the containing block is the viewport
                break;
            };
            let display = cb_style.clone_display();
            if display.inside() == DisplayInside::TableCell {
                cell = Some(cb_id);
                break;
            }
            let is_inline =
                display.outside() == DisplayOutside::Inline && display.inside() == DisplayInside::Flow;
            let is_contents = display.inside() == DisplayInside::Contents;
            if is_inline
                || is_contents
                || (width_kind(&cb_style) == WidthKind::Auto && !cb_node.is_out_of_flow())
            {
                cb = cb_node.parent;
                continue;
            }
            break;
        }
        let Some(cell_id) = cell else {
            break;
        };
        let cell_node = &doc.nodes[cell_id];
        let Some(cell_style) = cell_node.primary_styles() else {
            break;
        };
        if width_kind(&cell_style) == WidthKind::Other {
            break;
        }
        drop(cell_style);
        let colspan = cell_node
            .attr(local_name!("colspan"))
            .and_then(|val| val.parse::<u16>().ok())
            .unwrap_or(1);
        let mut outer = cell_node.parent;
        while let Some(id) = outer {
            if doc.nodes[id].flags.is_table_root() {
                break;
            }
            outer = doc.nodes[id].parent;
        }
        let Some(outer_id) = outer else {
            break;
        };
        let outer_auto = doc.nodes[outer_id]
            .primary_styles()
            .is_none_or(|style| width_kind(&style) == WidthKind::Auto);
        if colspan > 1 || outer_auto {
            return false;
        }
        table = Some(outer_id);
    }
    true
}

impl TableTreeWrapper<'_, '_> {
    /// Measure a cell's min-content or max-content border-box width. Like WebKit's
    /// preferred widths of a cell, this ignores the cell's own `width`.
    /// WAFTMAIL: the largest min-content width of the table's captions, with their set
    /// horizontal margins. Like a cell's, it is a LayoutUnit rounded up to 1/64px in WebKit.
    pub(crate) fn captions_min_width(&mut self) -> f32 {
        use taffy::{CoreStyle as _, MaybeResolve as _};
        let ctx = Arc::clone(&self.ctx);
        let mut width = 0.0f32;
        for caption in ctx.captions.iter().copied() {
            let input = taffy::LayoutInput {
                run_mode: taffy::RunMode::ComputeSize,
                sizing_mode: taffy::SizingMode::InherentSize,
                axis: taffy::RequestedAxis::Horizontal,
                known_dimensions: taffy::Size::NONE,
                known_dimensions_are_definite: taffy::Size {
                    width: true,
                    height: true,
                },
                parent_size: taffy::Size::NONE,
                available_space: taffy::Size {
                    width: taffy::AvailableSpace::MinContent,
                    height: taffy::AvailableSpace::MaxContent,
                },
                vertical_margins_are_collapsible: taffy::Line::FALSE,
            };
            let size = self
                .doc
                .compute_child_layout(crate::taffy_node_id(caption), input)
                .size;
            let margin = self.doc.nodes[caption]
                .layout_style()
                .margin()
                .map(|margin| margin.maybe_resolve(None, resolve_calc_value).unwrap_or(0.0));
            let min = ((size.width * 64.0 - 1e-3).ceil() / 64.0).max(0.0);
            width = width.max(min + margin.left + margin.right);
        }
        width
    }

    fn measure_cell(&mut self, index: usize, available: taffy::AvailableSpace) -> f32 {
        let input = taffy::LayoutInput {
            run_mode: taffy::RunMode::ComputeSize,
            sizing_mode: taffy::SizingMode::ContentSize,
            axis: taffy::RequestedAxis::Horizontal,
            known_dimensions: taffy::Size::NONE,
            known_dimensions_are_definite: taffy::Size {
                width: true,
                height: true,
            },
            parent_size: taffy::Size::NONE,
            available_space: taffy::Size {
                width: available,
                height: taffy::AvailableSpace::MaxContent,
            },
            vertical_margins_are_collapsible: taffy::Line::FALSE,
        };
        self.compute_child_layout(taffy::NodeId::from(index), input)
            .size
            .width
    }

    /// WAFTMAIL: resolve the table's width and column widths with WebKit's automatic
    /// table layout algorithm, and set up the grid style to lay the cells out in them.
    /// Returns early with the table's size when only its width was asked for.
    pub(crate) fn resolve_auto_layout(
        &mut self,
        table_id: NodeId,
        inputs: &mut taffy::LayoutInput,
    ) -> Option<taffy::LayoutOutput> {
        let ctx = Arc::clone(&self.ctx);
        let num_columns = ctx.eff_column_widths.len();
        if ctx.is_fixed || num_columns == 0 || ctx.cells.is_empty() {
            return None;
        }

        // WAFTMAIL: WebKit keeps a cell's preferred widths as LayoutUnits rounded up to
        // 1/64px (`LayoutUnit::fromFloatCeil`, then `ceilToFloat`), so a shrink-to-fit table of
        // two cells holding "a" is 24.16px wide, not 24.12px (the float noise of a width that
        // is a whole number of 1/64px is not rounded up)
        let ceil_64 = |width: f32| ((width * 64.0 - 1e-3).ceil() / 64.0).max(0.0);
        let mut cells = Vec::with_capacity(ctx.cells.len());
        for (index, cell) in ctx.cells.iter().enumerate() {
            let min = ceil_64(self.measure_cell(index, taffy::AvailableSpace::MinContent));
            // A cell with a fixed width prefers that width (but never less than its
            // min-content width) over its content's max-content width
            // (`RenderBlockFlow::computeIntrinsicLogicalWidths` for table cells)
            let max = match cell.width {
                WidthSpec::Fixed(width) if width > 0.0 => width,
                _ => ceil_64(self.measure_cell(index, taffy::AvailableSpace::MaxContent)),
            };
            cells.push(super::auto_table::CellInput {
                col: cell.eff_column as usize,
                eff_span: cell.eff_span as usize,
                colspan: cell.colspan as usize,
                width: cell.width,
                has_content: cell.has_content,
                min,
                max: max.max(min),
            });
        }

        let style = &ctx.style;
        let spacing = style.gap.width.into_raw().value();
        let mut algorithm =
            super::auto_table::AutoTableLayout::new(&ctx.eff_column_widths, &cells, spacing);
        let scale = should_scale_columns(self.doc, table_id);
        let (columns_min, columns_max) = algorithm.intrinsic_widths(scale);

        let parent_width = inputs.parent_size.width;
        let padding = style.padding.resolve_or_zero(parent_width, resolve_calc_value);
        let border = style.border.resolve_or_zero(parent_width, resolve_calc_value);
        let extra = padding.left
            + padding.right
            + border.left
            + border.right
            + spacing * (num_columns - 1) as f32;
        // The `width` of an HTML table includes its borders and padding; that of a CSS
        // table does too unless it is `box-sizing: content-box`
        let own_edges = if ctx.is_html_table || style.box_sizing == taffy::BoxSizing::BorderBox
        {
            0.0
        } else {
            let own_padding = match ctx.border_collapse {
                BorderCollapse::Separate => padding.left + padding.right - 2.0 * spacing,
                BorderCollapse::Collapse => 0.0,
            };
            border.left + border.right + own_padding.max(0.0)
        };
        let resolve = |raw: taffy::CompactLength| -> Option<f32> {
            match raw.tag() {
                taffy::CompactLength::AUTO_TAG => None,
                taffy::CompactLength::LENGTH_TAG => Some(raw.value() + own_edges),
                taffy::CompactLength::PERCENT_TAG => {
                    parent_width.map(|w| w * raw.value() + own_edges)
                }
                _ => parent_width
                    .map(|w| resolve_calc_value(raw.calc_value(), w) + own_edges),
            }
        };

        let mut min_pref = columns_min + extra;
        let mut max_pref = columns_max + extra;
        // A fixed width is both the min-content and max-content width (if it is larger)
        if style.size.width.into_raw().tag() == taffy::CompactLength::LENGTH_TAG {
            if let Some(width) = resolve(style.size.width.into_raw()).filter(|w| *w > 0.0) {
                min_pref = min_pref.max(width);
                max_pref = min_pref;
            }
        }
        // WAFTMAIL: a table is at least as wide as the min-content width of each of its
        // captions (`RenderTable::computePreferredLogicalWidths`)
        let captions_min = self.captions_min_width();
        if captions_min > min_pref {
            min_pref = captions_min;
            max_pref = max_pref.max(min_pref);
        }
        if style.min_size.width.into_raw().tag() == taffy::CompactLength::LENGTH_TAG {
            if let Some(min_width) = resolve(style.min_size.width.into_raw()).filter(|w| *w > 0.0) {
                max_pref = max_pref.max(min_width);
                min_pref = min_pref.max(min_width);
            }
        }
        if style.max_size.width.into_raw().tag() == taffy::CompactLength::LENGTH_TAG {
            if let Some(max_width) = resolve(style.max_size.width.into_raw()) {
                max_pref = max_pref.min(max_width).max(min_pref);
            }
        }

        let width = match inputs.known_dimensions.width {
            Some(width) => width,
            None => match inputs.available_space.width {
                taffy::AvailableSpace::MinContent => min_pref,
                taffy::AvailableSpace::MaxContent => max_pref,
                taffy::AvailableSpace::Definite(available) => {
                    let mut width = match resolve(style.size.width.into_raw()).filter(|w| *w > 0.0) {
                        Some(width) => width,
                        None => available.max(0.0).min(max_pref),
                    };
                    if let Some(max_width) = resolve(style.max_size.width.into_raw()) {
                        width = width.min(max_width);
                    }
                    width = width.max(min_pref);
                    if let Some(min_width) = resolve(style.min_size.width.into_raw()) {
                        width = width.max(min_width);
                    }
                    width
                }
            },
        };

        if inputs.run_mode == taffy::RunMode::ComputeSize
            && inputs.axis == taffy::RequestedAxis::Horizontal
        {
            return Some(taffy::LayoutOutput::from_outer_size(taffy::Size {
                width,
                height: 0.0,
            }));
        }

        let column_widths = algorithm.layout(width - extra);
        let mut grid_style = ctx.style.clone();
        grid_style.grid_template_columns = column_widths
            .into_iter()
            .map(|width| {
                let track: TrackSizingFunction = style_helpers::length(width);
                track.into()
            })
            .collect();
        grid_style.size.width = style_helpers::auto();
        grid_style.min_size.width = style_helpers::auto();
        grid_style.max_size.width = style_helpers::auto();
        self.style_override = Some(grid_style);
        inputs.known_dimensions.width = Some(width);
        inputs.known_dimensions_are_definite.width = true;
        None
    }
}

impl taffy::TraversePartialTree for TableTreeWrapper<'_, '_> {
    type ChildIter<'a>
        = RangeIter
    where
        Self: 'a;

    #[inline(always)]
    fn child_ids(&self, _node_id: taffy::NodeId) -> Self::ChildIter<'_> {
        RangeIter(0..self.ctx.cells.len())
    }

    #[inline(always)]
    fn child_count(&self, _node_id: taffy::NodeId) -> usize {
        self.ctx.cells.len()
    }

    #[inline(always)]
    fn get_child_id(&self, _node_id: taffy::NodeId, index: usize) -> taffy::NodeId {
        index.into()
    }
}
impl taffy::TraverseTree for TableTreeWrapper<'_, '_> {}

impl taffy::LayoutPartialTree for TableTreeWrapper<'_, '_> {
    type CoreContainerStyle<'a>
        = &'a taffy::Style<Atom>
    where
        Self: 'a;

    type CustomIdent = Atom;

    fn get_core_container_style(&self, _node_id: taffy::NodeId) -> &taffy::Style<Atom> {
        self.style_override.as_ref().unwrap_or(&self.ctx.style)
    }

    fn resolve_calc_value(&self, calc: CalcHandle, parent_size: f32) -> f32 {
        resolve_calc_value(calc, parent_size)
    }

    fn set_unrounded_layout(&mut self, node_id: taffy::NodeId, layout: &taffy::Layout) {
        let node_id = crate::taffy_node_id(self.ctx.cells[usize::from(node_id)].node_id);
        self.doc.set_unrounded_layout(node_id, layout)
    }

    fn compute_child_layout(
        &mut self,
        node_id: taffy::NodeId,
        inputs: taffy::tree::LayoutInput,
    ) -> taffy::LayoutOutput {
        let cell = &self.ctx.cells[usize::from(node_id)];
        let node_id = crate::taffy_node_id(cell.node_id);
        self.doc.compute_child_layout(node_id, inputs)
    }
}

impl taffy::LayoutGridContainer for TableTreeWrapper<'_, '_> {
    type GridContainerStyle<'a>
        = &'a taffy::Style<Atom>
    where
        Self: 'a;

    type GridItemStyle<'a>
        = &'a taffy::Style<Atom>
    where
        Self: 'a;

    fn get_grid_container_style(&self, node_id: taffy::NodeId) -> Self::GridContainerStyle<'_> {
        self.get_core_container_style(node_id)
    }

    fn get_grid_child_style(&self, child_node_id: taffy::NodeId) -> Self::GridItemStyle<'_> {
        &self.ctx.cells[usize::from(child_node_id)].style
    }

    fn set_detailed_grid_info(
        &mut self,
        _node_id: taffy::NodeId,
        detailed_grid_info: DetailedGridInfo<Atom>,
    ) {
        *self.ctx.computed_grid_info.borrow_mut() = Some(detailed_grid_info);
    }
}

/// WAFTMAIL: a caption's border-box width and margins in a table `table_width` wide. Its
/// containing block is the table's border box (WebKit's
/// `RenderTableCaption::containingBlockLogicalWidthForContent`): an `auto` width fills it
/// less the margins, and `auto` margins share what a set width leaves of it (CSS 2.1
/// §10.3.3). Vertical margins never collapse, and `auto` ones are zero.
fn caption_box(
    state: &LayoutPassState<'_>,
    caption: NodeId,
    table_width: f32,
) -> (f32, taffy::Rect<f32>, taffy::Rect<f32>, taffy::Rect<f32>) {
    use taffy::{CoreStyle as _, MaybeMath as _, MaybeResolve as _};
    let style = state.nodes[caption].layout_style();
    let parent = Some(table_width);
    let padding = style.padding().resolve_or_zero(parent, resolve_calc_value);
    let border = style.border().resolve_or_zero(parent, resolve_calc_value);
    let edges = padding.left + padding.right + border.left + border.right;
    let content_box = style.box_sizing() == taffy::BoxSizing::ContentBox;
    let border_box =
        |size: Option<f32>| size.map(|size| if content_box { size + edges } else { size });
    let margin = style
        .margin()
        .map(|margin| margin.maybe_resolve(parent, resolve_calc_value));
    let set_margins = margin.left.unwrap_or(0.0) + margin.right.unwrap_or(0.0);
    let width = border_box(style.size().width.maybe_resolve(parent, resolve_calc_value));
    let is_auto = width.is_none();
    let max = border_box(style.max_size().width.maybe_resolve(parent, resolve_calc_value));
    let min = border_box(style.min_size().width.maybe_resolve(parent, resolve_calc_value));
    let width = width
        .unwrap_or(table_width - set_margins)
        .maybe_min(max)
        .maybe_max(min)
        .max(edges);
    let free = if is_auto { 0.0 } else { (table_width - width - set_margins).max(0.0) };
    let (left, right) = match (margin.left, margin.right) {
        (None, None) => (free / 2.0, free / 2.0),
        (None, Some(right)) => (free, right),
        (Some(left), None) => (left, free),
        (Some(left), Some(right)) => (left, right),
    };
    let margin = taffy::Rect {
        left,
        right,
        top: margin.top.unwrap_or(0.0),
        bottom: margin.bottom.unwrap_or(0.0),
    };
    (width, margin, padding, border)
}

/// WAFTMAIL: lays out a table's captions, as WebKit does (`RenderTable::layout` and
/// `layoutCaption`): those with `caption-side: top` stack above the table grid in document
/// order, and the others below it. The grid (its cells, out-of-flow candidates and
/// baselines) moves down by the height of the captions above it, and the table's height
/// adds the height of every caption and its margins. The table paints its background and
/// borders around the grid only (blitz-paint's `table_decoration_frame`).
pub(crate) fn place_captions(
    state: &mut LayoutPassState<'_>,
    ctx: &TableContext,
    run_mode: taffy::RunMode,
    first_order: u32,
    output: &mut taffy::LayoutOutput,
) {
    use style::values::specified::table::CaptionSide;
    let table_width = output.size.width;
    let is_bottom = |caption: &NodeId| {
        state.nodes[*caption]
            .primary_styles()
            .is_some_and(|style| style.get_inherited_table().caption_side == CaptionSide::Bottom)
    };
    let (bottom, top): (Vec<NodeId>, Vec<NodeId>) =
        ctx.captions.iter().copied().partition(is_bottom);

    let mut placed: Vec<(NodeId, taffy::Layout)> = Vec::with_capacity(ctx.captions.len());
    // The captions' scrollable overflow, relative to the table's top left
    let mut caption_overflow = taffy::Rect::<f32>::ZERO;
    let mut oof_candidates = taffy::OofCandidates::new();
    let mut layout_caption = |state: &mut LayoutPassState<'_>, caption: NodeId, y: f32| -> f32 {
        let (width, margin, padding, border) = caption_box(state, caption, table_width);
        let mut caption_output = state.compute_child_layout(
            crate::taffy_node_id(caption),
            taffy::LayoutInput {
                run_mode,
                sizing_mode: taffy::SizingMode::InherentSize,
                axis: taffy::RequestedAxis::Both,
                known_dimensions: taffy::Size {
                    width: Some(width),
                    height: None,
                },
                known_dimensions_are_definite: taffy::Size {
                    width: true,
                    height: false,
                },
                parent_size: taffy::Size {
                    width: Some(table_width),
                    height: None,
                },
                available_space: taffy::Size {
                    width: taffy::AvailableSpace::Definite(width),
                    height: taffy::AvailableSpace::MaxContent,
                },
                vertical_margins_are_collapsible: taffy::Line::FALSE,
            },
        );
        let location = taffy::Point {
            x: margin.left,
            y: y + margin.top,
        };
        let size = caption_output.size;
        if run_mode == taffy::RunMode::PerformLayout {
            let order = first_order + placed.len() as u32;
            let layout = taffy::Layout {
                order,
                location,
                size,
                scrollable_overflow_rect: caption_output.scrollable_overflow_rect,
                scrollbar_size: taffy::Size::ZERO,
                border,
                padding,
                margin,
            };
            placed.push((caption, layout));
            let own = caption_output.scrollable_overflow_rect.rect();
            let overflow = &mut caption_overflow;
            overflow.left = overflow.left.min(location.x + own.left.min(0.0));
            overflow.right = overflow.right.max(location.x + own.right.max(size.width));
            overflow.bottom = overflow.bottom.max(location.y + own.bottom.max(size.height));
            caption_output.oof_candidates.translate(location);
            oof_candidates.append(&mut caption_output.oof_candidates);
        }
        location.y + size.height + margin.bottom
    };

    let mut y = 0.0;
    for caption in top {
        y = layout_caption(state, caption, y);
    }
    let above = y;
    y += output.size.height;
    for caption in bottom {
        y = layout_caption(state, caption, y);
    }
    let added = y - output.size.height;
    output.size.height = y;
    output.baselines.first = output.baselines.first.map(|baseline| baseline + above);
    output.baselines.last = output.baselines.last.map(|baseline| baseline + above);

    if run_mode != taffy::RunMode::PerformLayout {
        return;
    }
    for (caption, layout) in &placed {
        state.set_unrounded_layout(crate::taffy_node_id(*caption), layout);
    }
    if above != 0.0 {
        for cell in &ctx.cells {
            state.nodes[cell.node_id].unrounded_layout_mut().location.y += above;
        }
        output.oof_candidates.translate(taffy::Point { x: 0.0, y: above });
    }
    output.oof_candidates.append(&mut oof_candidates);
    if let Some(area) = output.oof_positioning_area.as_mut() {
        area.size.height += added;
    }
    // The grid's overflow moves down with it
    let mut overflow = output.scrollable_overflow_rect.rect();
    overflow.top = (overflow.top + above).min(0.0);
    overflow.bottom = (overflow.bottom + above).max(y).max(caption_overflow.bottom);
    overflow.left = overflow.left.min(caption_overflow.left);
    overflow.right = overflow.right.max(caption_overflow.right);
    output.scrollable_overflow_rect =
        taffy::ScrollableOverflow::new(overflow, output.scrollable_overflow_rect.is_reversed());
}

/// WAFTMAIL: the first baseline of an inline-level table, as WebKit computes it
/// (`RenderTable::firstLineBaseline` and `RenderTableSection::firstLineBaseline`): if a cell
/// of the first row is baseline-aligned, the row's baseline (`grid_baseline`), and otherwise
/// the bottom of the lowest content of the row's cells (which are middle-aligned by
/// default). So an inline table of one line of text sits on the line by its bottom, not by
/// the baseline of its text. Measuring the cells' content costs a layout, so this is only
/// done for tables on a line, where the baseline places the table.
pub(crate) fn inline_table_baseline(
    state: &mut LayoutPassState<'_>,
    ctx: &TableContext,
    grid_baseline: Option<f32>,
) -> Option<f32> {
    let Some(first_row) = ctx.cells.iter().map(|cell| cell.row).min() else {
        return grid_baseline;
    };
    let mut alignments = Vec::new();
    for cell in ctx.cells.iter().filter(|cell| cell.row == first_row) {
        let Some(style) = state.nodes[cell.node_id].primary_styles() else {
            continue;
        };
        // `vertical-align: baseline` (and `sub`, `super`, lengths…) aligns by the baseline
        let Some(align) = stylo_taffy::convert::table_cell_vertical_align(&style) else {
            return grid_baseline;
        };
        alignments.push((cell.node_id, align));
    }

    let mut baseline: Option<f32> = None;
    for (cell, align) in alignments {
        let layout = *state.nodes[cell].unrounded_layout();
        let natural = state
            .compute_child_layout(
                crate::taffy_node_id(cell),
                taffy::LayoutInput {
                    run_mode: taffy::RunMode::ComputeSize,
                    sizing_mode: taffy::SizingMode::ContentSize,
                    axis: taffy::RequestedAxis::Vertical,
                    known_dimensions: taffy::Size {
                        width: Some(layout.size.width),
                        height: None,
                    },
                    known_dimensions_are_definite: taffy::Size {
                        width: true,
                        height: false,
                    },
                    parent_size: taffy::Size::NONE,
                    available_space: taffy::Size {
                        width: taffy::AvailableSpace::Definite(layout.size.width),
                        height: taffy::AvailableSpace::MaxContent,
                    },
                    vertical_margins_are_collapsible: taffy::Line::FALSE,
                },
            )
            .size
            .height;
        let edges = layout.border.top + layout.border.bottom + layout.padding.top + layout.padding.bottom;
        let content = natural - edges;
        // Only cells with content have a baseline
        if content <= 0.0 {
            continue;
        }
        let free = (layout.size.height - natural).max(0.0);
        let offset = match align.keyword() {
            taffy::AlignContentKeyword::Center => free / 2.0,
            taffy::AlignContentKeyword::End | taffy::AlignContentKeyword::FlexEnd => free,
            _ => 0.0,
        };
        let bottom = layout.location.y + layout.border.top + layout.padding.top + offset + content;
        baseline = Some(baseline.map_or(bottom, |baseline: f32| baseline.max(bottom)));
    }
    baseline.or(grid_baseline)
}
