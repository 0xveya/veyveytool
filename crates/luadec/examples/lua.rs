//! Write compiled scripts as Lua next to each other in a folder: `lua
//! <out-dir> <file.lua>...`. With `-` as the folder it prints the text. Then it
//! compares that text with the one made from the graphs: how long both take,
//! how many jumps and unread names are left and how deep it nests.
use std::path::Path;
use std::time::{Duration, Instant};
use veyveytool_luadec::lua::{Stat, StatKind};

#[derive(Debug, Default)]
struct Shape {
    gotos: usize,
    unread: usize,
    /// Of the functions, how deep each one goes.
    deepest: Vec<usize>,
}

impl Shape {
    fn add(&mut self, text: &str) {
        let mut deepest = 0;
        for line in text.lines() {
            let words = line.trim_start_matches(' ');
            deepest = deepest.max((line.len() - words.len()) / 4);
            self.gotos += usize::from(words.starts_with("goto ") || words.contains(" goto "));
            self.unread += usize::from(words.contains(":?(") || words.contains("[?]"));
        }
        self.deepest.push(deepest);
    }

    fn print(mut self, name: &str, time: Duration) {
        self.deepest.sort_unstable();
        let last = self.deepest.len().saturating_sub(1);
        let deepest = |part: usize| self.deepest.get(last * part / 1000).unwrap_or(&0);
        eprintln!(
            "{name}: {time:?}, {} gotos, {} unread names, nested {} deep, 99% up to {}, 90% up to {}",
            self.gotos,
            self.unread,
            deepest(1000),
            deepest(990),
            deepest(900),
        );
    }
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("usage: lua <out-dir|-> <file.lua>...");
    let (mut graphs, mut trees) = (Shape::default(), Shape::default());
    let (mut slow, mut fast) = (Duration::ZERO, Duration::ZERO);
    for path in args {
        let data = std::fs::read(&path)?;
        if !data.starts_with(b"\x1bLua") {
            continue;
        }
        let start = Instant::now();
        let views = veyveytool_luadec::decompile_chunk(&data)?;
        let sources: Vec<String> = views.iter().map(|view| view.source()).collect();
        slow += start.elapsed();
        let start = Instant::now();
        let script = veyveytool_luadec::lua::read(&data)?;
        let texts: Vec<_> = (0..views.len()).map(|index| script.text(index)).collect();
        fast += start.elapsed();
        for (source, text) in sources.iter().zip(&texts).skip(1) {
            graphs.add(source);
            // Its first and last line are not in the other one.
            let lines = text
                .text
                .lines()
                .filter_map(|line| line.strip_prefix("    "));
            trees.add(&lines.collect::<Vec<_>>().join("\n"));
        }
        for function in &script.functions {
            if let [
                Stat {
                    kind: StatKind::Unread(why),
                    ..
                },
            ] = function.body.as_slice()
            {
                println!("{path}: function {}: {why}", function.name);
            }
        }
        let whole = script.whole();
        if out == "-" {
            print!("{}", whole.text);
        } else {
            let name = Path::new(&path).file_name().expect("a file");
            std::fs::write(Path::new(&out).join(name), whole.text)?;
        }
    }
    graphs.print("graphs", slow);
    trees.print("trees", fast);
    Ok(())
}
