//! The draw phase: a terminal's grid is still there when the draw reads it.

use super::*;

/// `screens` moved below the draw decision, and this is why that is safe: it
/// *reads* the child's grid under alacritty's lock and advances nothing, so
/// gathering it inside the drawing arm can only ever hand `draw` the same
/// screenful or a fresher one — never a drained one.
///
/// The other half of the move is that a frame with new output is always a
/// frame that draws: `Term::sync` calls `Editor::touch` when the grid's text
/// changes, which is what moves `generation` and makes `drew` true. Without
/// that the grid would be gathered on a frame that never showed it, and a
/// terminal would go stale until something else happened to redraw.
///
/// `/bin/cat` because it echoes and then stays alive: a child that exits is
/// retired out of the session list, and there would be no grid left to ask
/// about.
#[test]
fn a_terminals_grid_is_still_there_when_the_draw_asks_for_it() {
    let mut ed = Editor::new();
    let mut term = Term::default();
    term.run(&mut ed, "run:zemacs-grid-test:/bin/cat");
    let Some(&id) = term.buffers().first() else {
        return; // no PTY in this sandbox, nothing to assert about
    };
    let sizes = [(id, 40, 8)];

    term.key(&ed, Key::Char('z'));
    term.key(&ed, Key::Enter);

    // The child echoes on its own schedule, so this is a deadline rather
    // than a fixed number of turns.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut moved = false;
    while Instant::now() < deadline && !ed.buffer.text.to_string().contains('z') {
        let was = ed.generation;
        term.sync(&mut ed, &sizes);
        moved |= ed.generation != was;
        std::thread::sleep(Duration::from_millis(10));
    }

    let shown = ed.buffer.text.to_string();
    assert!(shown.contains('z'), "the child never echoed: {shown:?}");
    assert!(
        moved,
        "output landed without moving the generation — the frame that \
             gathers the grid would not have drawn it"
    );

    // Twice in a row with no `sync` between: the second read is what `draw`
    // now gets, and it has to be the same screenful as the first.
    let early = term.screens(&ed);
    let late = term.screens(&ed);
    assert_eq!(early.len(), 1, "one visible, unfrozen session");
    assert_eq!(early[0].0, id);
    assert!(early[0].1.to_text().contains('z'), "the grid has the echo in it");
    assert_eq!(early[0].1.to_text(), late[0].1.to_text());
    assert_eq!(early[0].1.cells.len(), late[0].1.cells.len());

    term.hangup();
}
