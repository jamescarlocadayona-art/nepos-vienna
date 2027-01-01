pub type SudokuGrid = [[u8; 9]; 9];

pub fn sudoku_valid(grid: &SudokuGrid) -> bool {
    for row in 0..9 {
        let mut seen = [false; 10];
        for column in 0..9 {
            let value = grid[row][column];
            if value > 9 || (value != 0 && seen[value as usize]) {
                return false;
            }
            if value != 0 {
                seen[value as usize] = true;
            }
        }
    }
    for column in 0..9 {
        let mut seen = [false; 10];
        for row in 0..9 {
            let value = grid[row][column];
            if value > 9 || (value != 0 && seen[value as usize]) {
                return false;
            }
            if value != 0 {
                seen[value as usize] = true;
            }
        }
    }
    for box_row in (0..9).step_by(3) {
        for box_column in (0..9).step_by(3) {
            let mut seen = [false; 10];
            for row in box_row..box_row + 3 {
                for column in box_column..box_column + 3 {
                    let value = grid[row][column];
                    if value > 9 || (value != 0 && seen[value as usize]) {
                        return false;
                    }
                    if value != 0 {
                        seen[value as usize] = true;
                    }
                }
            }
        }
    }
    true
}

pub fn sudoku_solve(grid: &mut SudokuGrid) -> bool {
    for row in 0..9 {
        for column in 0..9 {
            if grid[row][column] == 0 {
                for value in 1..=9 {
                    grid[row][column] = value;
                    if sudoku_valid(grid) && sudoku_solve(grid) {
                        return true;
                    }
                    grid[row][column] = 0;
                }
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sudoku_solver_fills_a_classic_puzzle() {
        let mut grid = [[0u8; 9]; 9];
        grid[0][0..9].copy_from_slice(&[5,3,0,0,7,0,0,0,0]);
        assert!(sudoku_solve(&mut grid));
        assert!(sudoku_valid(&grid));
    }
}
