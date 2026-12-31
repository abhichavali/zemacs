//! Box drawing characters: what each looks like, and that they join.

use super::*;

fn picture(c: char, w: i32, h: i32) -> Vec<String> {
    let mask = box_mask(c, w, h);
    mask.chunks(w as usize).map(|row| row.iter().map(|&a| if a > 127 { '#' } else { '.' }).collect()).collect()
}

/// The parts of `c` that touch each edge of its cell: up, right, down, left.
fn edges(c: char, w: i32, h: i32) -> [Vec<u8>; 4] {
    let mask = box_mask(c, w, h);
    let at = |x: i32, y: i32| mask[(y * w + x) as usize];
    [
        (0..w).map(|x| at(x, 0)).collect(),
        (0..h).map(|y| at(w - 1, y)).collect(),
        (0..w).map(|x| at(x, h - 1)).collect(),
        (0..h).map(|y| at(0, y)).collect(),
    ]
}

/// The point of drawing them here. Every arm leaves its cell where the arm of the
/// next one enters, for every pair, in cells of awkward sizes: at the shipped
/// font's own, with its own glyphs, a rule stepped a pixel at every corner.
#[test]
fn every_line_meets_the_same_line_in_the_next_cell() {
    let plain = [
        ('─', '│'), ('━', '┃'), ('═', '║'),
    ];
    for (w, h) in [(10, 21), (19, 51), (20, 45), (7, 13)] {
        for n in 0x2500..=0x2570u32 {
            let c = char::from_u32(n).unwrap();
            if matches!(n, 0x2504..=0x250B | 0x254C..=0x254F) {
                continue; // a dash may begin with its gap
            }
            let mine = edges(c, w, h);
            for (side, edge) in mine.iter().enumerate() {
                if edge.iter().all(|a| *a == 0) {
                    continue;
                }
                let joins = plain.iter().any(|(across, upright)| {
                    let line = if side % 2 == 1 { across } else { upright };
                    edges(*line, w, h)[side] == *edge
                });
                assert!(joins, "{c} leaves a {w} by {h} cell at side {side} where no line runs: {edge:?}");
            }
        }
    }
}

#[test]
fn a_double_line_keeps_both_its_rails_round_corners_and_through_junctions() {
    assert_eq!(
        picture('╔', 9, 9),
        [".........", ".........", ".........", "...######", "...#.....", "...#.####", "...#.#...", "...#.#...", "...#.#..."],
    );
    assert_eq!(
        picture('╬', 9, 9),
        ["...#.#...", "...#.#...", "...#.#...", "####.####", ".........", "####.####", "...#.#...", "...#.#...", "...#.#..."],
    );
    // A single line that crosses a double one is whole; one that ends in it stops
    // at the nearer rail.
    assert_eq!(picture('╪', 9, 9)[4], "....#....");
    assert_eq!(picture('╤', 9, 9)[3..6], ["#########", ".........", "#########"]);
    assert_eq!(picture('╤', 9, 9)[6], "....#....");
}

#[test]
fn a_light_and_a_heavy_arm_are_a_line_and_one_twice_as_thick() {
    assert_eq!(
        picture('┝', 8, 8),
        ["...#....", "...#....", "...#....", "...#####", "...#####", "...#....", "...#....", "...#...."],
    );
    assert_eq!(picture('╷', 8, 8)[..3], ["........"; 3]);
}

/// A dashed rule is as many dashes as its name says in each cell, and two cells
/// of it are twice as many at the same step and not a long one where they meet.
#[test]
fn a_dashed_line_keeps_its_step_from_cell_to_cell() {
    for (c, n) in [('╌', 2), ('┄', 3), ('┈', 4)] {
        let row = |w: i32| picture(c, w, 9).into_iter().find(|r| r.contains('#')).expect("a line");
        let two = row(24).repeat(2);
        let dashes: Vec<&str> = two.split('.').filter(|d| !d.is_empty()).collect();
        assert_eq!(dashes.len(), n * 2, "{c}: {two}");
        assert!(dashes.windows(2).all(|d| d[0] == d[1]), "{c}: {two}");
    }
}

/// A bar chart is made of eighths, and each is as much of the cell as it says.
#[test]
fn blocks_cover_the_part_of_the_cell_their_names_say() {
    let ink = |c: char| box_mask(c, 16, 32).iter().map(|a| u32::from(*a)).sum::<u32>() as f32 / (16.0 * 32.0 * 255.0);
    for (i, c) in ('▁'..='█').enumerate() {
        assert_eq!(ink(c), (i + 1) as f32 / 8.0, "{c}");
    }
    for (i, c) in ('▉'..='▏').enumerate() {
        assert_eq!(ink(c), (7 - i) as f32 / 8.0, "{c}");
    }
    for (c, part) in [('▀', 0.5), ('▐', 0.5), ('▔', 0.125), ('▕', 0.125), ('▖', 0.25), ('▚', 0.5), ('▟', 0.75)] {
        assert_eq!(ink(c), part, "{c}");
    }
    assert!(ink('░') < ink('▒') && ink('▒') < ink('▓') && ink('▓') < 1.0);
    assert_eq!(picture('▚', 4, 4), ["##..", "##..", "..##", "..##"]);
    assert_eq!(picture('▙', 4, 4), ["##..", "##..", "####", "####"]);
    assert_eq!(picture('▜', 4, 4), ["####", "####", "..##", "..##"]);
}

/// Nothing in the range comes out blank, at any size down to a single pixel.
#[test]
fn every_character_in_the_range_draws_something() {
    for c in '\u{2500}'..='\u{259F}' {
        assert!(is_box(c) && box_mask(c, 19, 51).iter().any(|a| *a > 60), "{c} is blank");
        for (w, h) in [(1, 1), (2, 3), (0, 5)] {
            assert_eq!(box_mask(c, w, h).len(), (w * h) as usize);
        }
    }
    assert!(!is_box('⎿') && !is_box('■'));
}
