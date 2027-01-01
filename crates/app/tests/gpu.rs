//! A graphics card and the processor draw the same picture.
//!
//! There are two ways of carrying out a drawing (`crates/render/src/engine/`): shaders
//! on a card, which is what anybody looks at, and the same arithmetic in Rust, which is
//! what every other test looks at. What holds the two together is this: the editor is
//! started twice, each puts up every example of `runtime/graphics-gallery.lisp`, and the
//! pictures are compared. The card's editor draws in a window that is never shown.
//!
//! A machine without a card has nothing to compare, and the test says so and passes. It
//! finds out as an author would: by a shader that answers one colour and has another to
//! fall back on.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

/// How far apart a channel of a pixel may be, of 255: rounding, and the noise a
/// gradient is given so that it has no steps in it.
const CLOSE: u8 = 3;
/// How many pixels may be further apart than that. An edge at a slant is measured by
/// two kinds of arithmetic, and a few of its pixels fall either side of a step.
const ODD_ONES: usize = 400;

struct Zemacs {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    id: u64,
}

impl Drop for Zemacs {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Zemacs {
    fn start(home: &Path, renderer: Option<&str>) -> Zemacs {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zemacs"));
        match renderer {
            Some(r) => command.env("ZEMACS_RENDERER", r),
            None => command.env_remove("ZEMACS_RENDERER"),
        };
        let init = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/init.lisp");
        let mut child = command
            .arg("--control")
            .envs([("HOME", home.as_os_str()), ("ZEMACS_INIT", init.as_os_str()), ("ZEMACS_DENSITY", "2".as_ref())])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("the zemacs binary is built by `cargo test`");
        let stdin = child.stdin.take().expect("piped");
        let stdout = BufReader::new(child.stdout.take().expect("piped"));
        let mut z = Zemacs { child, stdin, stdout, id: 0 };
        z.until("ready", |f| f["event"] == "ready");
        z
    }

    fn until(&mut self, what: &str, f: impl Fn(&serde_json::Value) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            let mut line = String::new();
            assert!(self.stdout.read_line(&mut line).expect("a frame") > 0, "the editor hung up waiting for {what}");
            if f(&serde_json::from_str(&line).expect("a frame is JSON")) {
                return;
            }
        }
    }

    fn ask(&mut self, op: &str, mut args: serde_json::Value) {
        self.id += 1;
        let id = self.id;
        (args["id"], args["op"]) = (id.into(), op.into());
        writeln!(self.stdin, "{args}").and_then(|()| self.stdin.flush()).expect("the editor is reading");
        self.until(op, |f| f["id"] == id);
    }

    /// Put up what FORM answers, and take its picture.
    fn picture(&mut self, form: &str, to: &Path) -> Picture {
        let tag = format!("UP {}", self.id);
        self.ask("eval", serde_json::json!({ "form": format!("(progn (scene-set (block :pad 40 {form})) (message {tag:?}))") }));
        self.until(form, |f| f["event"] == "message" && f["text"] == tag.as_str());
        self.ask("screenshot", serde_json::json!({ "path": to }));
        Picture::open(to)
    }
}

struct Picture {
    size: (usize, usize),
    channels: usize,
    bytes: Vec<u8>,
}

impl Picture {
    fn open(path: &Path) -> Picture {
        let file = BufReader::new(std::fs::File::open(path).expect("a picture"));
        let mut reader = png::Decoder::new(file).read_info().expect("a PNG");
        let mut bytes = vec![0; reader.output_buffer_size().expect("its size")];
        let info = reader.next_frame(&mut bytes).expect("its pixels");
        Picture { size: (info.width as usize, info.height as usize), channels: info.color_type.samples(), bytes }
    }

    fn at(&self, x: usize, y: usize) -> &[u8] {
        let i = (y * self.size.0 + x) * self.channels;
        &self.bytes[i..i + 3]
    }

    /// How many pixels are further from OTHER's than `CLOSE`, and the furthest of them.
    /// Without the strip along the top: a real window keeps room there for its buttons.
    fn odd_ones(&self, other: &Picture) -> (usize, u8, Option<(usize, usize)>) {
        assert_eq!(self.size, other.size);
        let (mut many, mut worst, mut place) = (0, 0, None);
        for y in 80..self.size.1 {
            for x in 0..self.size.0 {
                let far = self.at(x, y).iter().zip(other.at(x, y)).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
                many += usize::from(far > CLOSE);
                if far > worst {
                    (worst, place) = (far, Some((x, y)));
                }
            }
        }
        (many, worst, place)
    }
}

/// The examples of the gallery but the one for shaders, by title.
fn examples() -> Vec<(String, String)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/graphics-gallery.lisp");
    let mut all: Vec<(String, String)> = Vec::new();
    for line in std::fs::read_to_string(path).expect("the gallery").lines() {
        match line.strip_prefix(";;; ").and_then(|l| l.split_once(" -- ")) {
            Some((title, _)) => all.push((title.to_string(), String::new())),
            None => {
                if let Some((_, source)) = all.last_mut() {
                    *source += line;
                    source.push('\n');
                }
            }
        }
    }
    all.retain(|(title, _)| title != "Shaders");
    all
}

#[test]
fn a_card_and_the_processor_draw_the_same_picture() {
    let home: PathBuf = std::env::temp_dir().join(format!("zgpu-{}", std::process::id()));
    std::fs::create_dir_all(&home).expect("a scratch home");
    let mut card = Zemacs::start(&home, Some("gpu"));

    let setup = "(progn (create-buffer \"*drawing*\") (set-motion \"none\"))";
    card.ask("eval", serde_json::json!({ "form": setup }));
    let probe = r##"(canvas :width 400 :height 400 '(rect 0 0 200 200 :fill (shader :source
        "float4 paint(float2 at, thread const Env& e) { return float4(0, 0, 1, 1); }" :else "#ff0000")))"##;
    let seen = card.picture(probe, &home.join("probe.png"));
    match seen.at(200, 300) {
        [255, 0, 0] => {
            eprintln!("skipped: no graphics card here");
            let _ = std::fs::remove_dir_all(&home);
            return;
        }
        blue => assert_eq!(blue, [0, 0, 255], "neither the shader nor what stands in for it"),
    }

    let mut plain = Zemacs::start(&home, None);
    plain.ask("eval", serde_json::json!({ "form": setup }));
    assert_eq!(plain.picture(probe, &home.join("probe.png")).at(200, 300), [255, 0, 0], "a shader with no card is its `:else`");

    let examples = examples();
    assert!(examples.len() >= 15, "{}", examples.len());
    let mut wrong = Vec::new();
    for (title, source) in &examples {
        let (a, b) = (home.join("card.png"), home.join("plain.png"));
        let (many, worst, place) = card.picture(source, &a).odd_ones(&plain.picture(source, &b));
        eprintln!("{title}: {many} pixels apart, by {worst} at most, at {place:?}");
        if many > ODD_ONES {
            wrong.push(title);
        }
    }
    assert!(wrong.is_empty(), "drawn in two ways: {wrong:?}");
    let _ = std::fs::remove_dir_all(&home);
}
