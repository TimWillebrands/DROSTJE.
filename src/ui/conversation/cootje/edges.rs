const THRESHOLD: i32 = 160;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Edges {
    columns: usize,
    rows: usize,
    cells: Vec<bool>,
}

fn sobel(signal: &[u8], columns: usize, rows: usize, column: usize, row: usize) -> (i32, i32) {
    let at = |dx: isize, dy: isize| {
        let x = (column as isize + dx).clamp(0, columns as isize - 1) as usize;
        let y = (row as isize + dy).clamp(0, rows as isize - 1) as usize;
        i32::from(signal[y * columns + x])
    };
    let across = at(1, -1) + 2 * at(1, 0) + at(1, 1) - at(-1, -1) - 2 * at(-1, 0) - at(-1, 1);
    let down = at(-1, 1) + 2 * at(0, 1) + at(1, 1) - at(-1, -1) - 2 * at(0, -1) - at(1, -1);
    (across, down)
}

fn along_gradient(across: i32, down: i32) -> (isize, isize) {
    let (wide, tall) = (across.abs() * 100, down.abs() * 100);
    if tall > across.abs() * 241 {
        (0, 1)
    } else if wide > down.abs() * 241 {
        (1, 0)
    } else if across.signum() == down.signum() {
        (1, 1)
    } else {
        (1, -1)
    }
}

impl Edges {
    pub(super) fn detect(signal: &[u8], columns: usize, rows: usize) -> Self {
        assert_eq!(signal.len(), columns * rows, "one signal per cell");
        let gradients: Vec<(i32, i32)> = (0..rows)
            .flat_map(|row| (0..columns).map(move |column| (column, row)))
            .map(|(column, row)| sobel(signal, columns, rows, column, row))
            .collect();
        let magnitude = |column: isize, row: isize| {
            if column < 0 || row < 0 || column >= columns as isize || row >= rows as isize {
                return 0;
            }
            let (across, down) = gradients[row as usize * columns + column as usize];
            across.abs() + down.abs()
        };
        let cells = gradients
            .iter()
            .enumerate()
            .map(|(ix, &(across, down))| {
                let (column, row) = ((ix % columns) as isize, (ix / columns) as isize);
                let here = across.abs() + down.abs();
                let (dx, dy) = along_gradient(across, down);
                here >= THRESHOLD
                    && here >= magnitude(column + dx, row + dy)
                    && here > magnitude(column - dx, row - dy)
            })
            .collect();
        Self {
            columns,
            rows,
            cells,
        }
    }

    #[cfg(test)]
    pub(super) fn from_marks(cells: &[bool], columns: usize, rows: usize) -> Self {
        assert_eq!(cells.len(), columns * rows, "one mark per cell");
        Self {
            columns,
            rows,
            cells: cells.to_vec(),
        }
    }

    pub(super) fn at(&self, column: isize, row: isize) -> bool {
        column >= 0
            && row >= 0
            && (column as usize) < self.columns
            && (row as usize) < self.rows
            && self.cells[row as usize * self.columns + column as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::Edges;

    const COLUMNS: usize = 40;
    const ROWS: usize = 30;

    fn grid(paint: impl Fn(usize, usize) -> u8) -> Edges {
        let signal: Vec<u8> = (0..ROWS)
            .flat_map(|row| (0..COLUMNS).map(move |column| (column, row)))
            .map(|(column, row)| paint(column, row))
            .collect();
        Edges::detect(&signal, COLUMNS, ROWS)
    }

    fn count(edges: &Edges, cells: impl Iterator<Item = (usize, usize)>) -> usize {
        cells
            .filter(|&(column, row)| edges.at(column as isize, row as isize))
            .count()
    }

    #[test]
    fn a_flat_field_has_no_edges() {
        for level in [0, 90, 255] {
            let edges = grid(|_, _| level);
            assert_eq!(
                count(
                    &edges,
                    (0..ROWS).flat_map(|r| (0..COLUMNS).map(move |c| (c, r)))
                ),
                0
            );
        }
    }

    #[test]
    fn a_shape_gets_a_thin_outline_and_nothing_inside_or_outside() {
        let inside =
            |column: usize, row: usize| (10..30).contains(&column) && (8..22).contains(&row);
        let edges = grid(|column, row| if inside(column, row) { 200 } else { 0 });
        for column in 12..28 {
            let crossing = count(&edges, (0..ROWS).map(|row| (column, row)));
            assert!((2..=4).contains(&crossing), "column {column}: {crossing}");
            assert!(!edges.at(column as isize, 15), "the inside stays dark");
            assert!(!edges.at(column as isize, 2), "the outside stays dark");
        }
        for row in 10..20 {
            let crossing = count(&edges, (0..COLUMNS).map(|column| (column, row)));
            assert!((2..=4).contains(&crossing), "row {row}: {crossing}");
        }
        assert!(
            edges.at(15, 7) || edges.at(15, 8),
            "the top border is an edge"
        );
    }

    #[test]
    fn weak_steps_are_ignored_and_inner_contrast_is_found() {
        let weak = grid(|column, _| if column < 20 { 100 } else { 120 });
        assert_eq!(count(&weak, (0..COLUMNS).map(|column| (column, 10))), 0);
        let eyes = grid(|column, _| if column < 20 { 150 } else { 255 });
        assert!(count(&eyes, (0..COLUMNS).map(|column| (column, 10))) >= 1);
    }

    #[test]
    fn outside_the_grid_is_never_an_edge() {
        let edges = grid(|column, _| if column < 20 { 0 } else { 255 });
        for (column, row) in [(-1, 5), (5, -1), (COLUMNS as isize, 5), (5, ROWS as isize)] {
            assert!(!edges.at(column, row));
        }
    }
}
