//! The command line. clap would be a tenth of the download; this reads the same
//! options and gives the same answers.
use std::fmt::Write as _;
use std::io::IsTerminal;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Cli {
    pub uninstall: bool,
    pub silent: bool,
    pub open: bool,
    pub desktop_shortcut: bool,
    pub replace: bool,
    pub licenses: bool,
    /// Stand-in for GitHub's API, for tests.
    pub api: Option<String>,
    /// `owner/name` of another repository, for tests.
    pub repository: Option<String>,
}

/// What to print instead of doing anything.
#[derive(Debug, PartialEq, Eq)]
pub struct Answer {
    /// With the styles of a terminal.
    text: String,
    is_error: bool,
}

struct Flag {
    name: &'static str,
    help: &'static str,
    kind: Kind,
    needs_silent: bool,
    /// Whether it makes no sense with `--uninstall`.
    is_for_installing: bool,
}

#[derive(Clone, Copy)]
enum Kind {
    Switch(fn(&mut Cli) -> &mut bool),
    /// Only for tests, so the help doesn't tell. Stands for what comes next.
    Value(&'static str, fn(&mut Cli) -> &mut Option<String>),
    Help,
    Version,
}

const fn flag(name: &'static str, help: &'static str, kind: Kind) -> Flag {
    let (needs_silent, is_for_installing) = (false, false);
    Flag {
        name,
        help,
        kind,
        needs_silent,
        is_for_installing,
    }
}

const SILENT: usize = 1;
const LICENSES: usize = 5;
static FLAGS: [Flag; 10] = [
    flag(
        "uninstall",
        "Remove veyveytool, keeping its settings and saves",
        Kind::Switch(|cli| &mut cli.uninstall),
    ),
    flag(
        "silent",
        "Work without a window",
        Kind::Switch(|cli| &mut cli.silent),
    ),
    Flag {
        needs_silent: true,
        is_for_installing: true,
        ..flag(
            "open",
            "Open veyveytool when it is installed",
            Kind::Switch(|cli| &mut cli.open),
        )
    },
    Flag {
        is_for_installing: true,
        ..flag(
            "desktop-shortcut",
            "Add a desktop shortcut (Windows)",
            Kind::Switch(|cli| &mut cli.desktop_shortcut),
        )
    },
    Flag {
        needs_silent: true,
        is_for_installing: true,
        ..flag(
            "replace",
            "Replace a veyveytool that came from somewhere else",
            Kind::Switch(|cli| &mut cli.replace),
        )
    },
    flag(
        "licenses",
        "Print the licences of the software and data in this program",
        Kind::Switch(|cli| &mut cli.licenses),
    ),
    flag("api", "", Kind::Value("API", |cli| &mut cli.api)),
    flag(
        "repository",
        "",
        Kind::Value("REPOSITORY", |cli| &mut cli.repository),
    ),
    flag("help", "Print help", Kind::Help),
    flag("version", "Print version", Kind::Version),
];

const BOLD: &str = "\x1b[1m";
const HEADING: &str = "\x1b[1m\x1b[4m";
const RED: &str = "\x1b[1m\x1b[31m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const END: &str = "\x1b[0m";

impl Flag {
    /// As an error names it.
    fn shown(&self) -> String {
        match self.kind {
            Kind::Value(value, _) => format!("{YELLOW}--{} <{value}>{END}", self.name),
            _ => format!("{YELLOW}--{}{END}", self.name),
        }
    }
}

impl Cli {
    /// Reads what the program was started with, or answers and ends it.
    pub fn from_args() -> Self {
        let mut args = std::env::args_os().map(|arg| arg.to_string_lossy().into_owned());
        let program = args.next().unwrap_or_default();
        let program = std::path::Path::new(&program).file_name();
        let program = program.map_or("veyveytool-setup".into(), |name| name.to_string_lossy());
        match Self::read(&program, args) {
            Ok(cli) => cli,
            Err(answer) => answer.exit(),
        }
    }

    fn read(program: &str, args: impl Iterator<Item = String>) -> Result<Self, Answer> {
        let mut cli = Self::default();
        let mut args = args.peekable();
        let mut used = Vec::new();
        let mut only_names = false;
        // An option whose value didn't come. Another mistake is told first.
        let mut waits: Option<&Flag> = None;
        let wrong = |what: String, usage: Option<String>| {
            let usage = usage.map_or(String::new(), |usage| {
                format!("\n{HEADING}Usage:{END} {BOLD}{program}{END} {usage}\n")
            });
            Answer {
                text: format!(
                    "{RED}error:{END} {what}\n{usage}\n\
                     For more information, try '{BOLD}--help{END}'.\n"
                ),
                is_error: true,
            }
        };
        let any = || Some("[OPTIONS]".to_owned());
        let unexpected = |arg: &str| format!("unexpected argument '{YELLOW}{arg}{END}' found");
        let unanswered = |flag: &Flag| {
            let shown = flag.shown();
            wrong(
                format!("a value is required for '{shown}' but none was supplied"),
                None,
            )
        };
        while let Some(arg) = args.next() {
            if only_names || arg == "-" || !arg.starts_with('-') {
                return Err(wrong(unexpected(&arg), any()));
            }
            let Some(long) = arg.strip_prefix("--") else {
                return Err(match arg.chars().nth(1) {
                    Some('h' | 'V') if let Some(flag) = waits => unanswered(flag),
                    Some('h') => help(program),
                    Some('V') => version(),
                    letter => {
                        let letter = letter.unwrap_or_default();
                        wrong(unexpected(&format!("-{letter}")), any())
                    }
                });
            };
            if long.is_empty() {
                only_names = true;
                continue;
            }
            let (name, value) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (long, None),
            };
            let Some(index) = FLAGS.iter().position(|flag| flag.name == name) else {
                let mut what = unexpected(&format!("--{name}"));
                if let Some(meant) = similar(name) {
                    let name = FLAGS[meant].name;
                    let _ = write!(
                        what,
                        "\n\n  {GREEN}tip:{END} a similar argument exists: '{GREEN}--{name}{END}'"
                    );
                    if !used.contains(&meant) {
                        used.push(meant);
                    }
                }
                return Err(wrong(what, Some(usage(&used))));
            };
            let flag = &FLAGS[index];
            if let (Kind::Switch(_) | Kind::Help | Kind::Version, Some(value)) = (flag.kind, value)
            {
                let what = format!(
                    "unexpected value '{YELLOW}{value}{END}' for '{BOLD}--{name}{END}' found; \
                     no more were expected"
                );
                let usage = match flag.kind {
                    _ if used.is_empty() => usage(&[index]),
                    Kind::Help | Kind::Version => format!("{} {}", usage(&[index]), any_of_them()),
                    _ => any_of_them(),
                };
                return Err(wrong(what, Some(usage)));
            }
            if let Some(flag) = waits {
                return Err(unanswered(flag));
            }
            let is_new = !used.contains(&index);
            match flag.kind {
                Kind::Help => return Err(help(program)),
                Kind::Version => return Err(version()),
                Kind::Switch(field) => *field(&mut cli) = true,
                Kind::Value(_, field) => {
                    let is_value = |arg: &String| arg == "-" || !arg.starts_with('-');
                    let value = value.map(str::to_owned).or_else(|| args.next_if(is_value));
                    let Some(value) = value else {
                        waits = Some(flag);
                        continue;
                    };
                    *field(&mut cli) = Some(value);
                }
            }
            if !is_new {
                let what = format!(
                    "the argument '{}' cannot be used multiple times",
                    flag.shown()
                );
                return Err(wrong(what, any()));
            }
            used.push(index);
        }
        if let Some(flag) = waits {
            return Err(unanswered(flag));
        }
        check(&used).map_err(|(what, usage)| wrong(what, Some(usage)))?;
        Ok(cli)
    }
}

/// Whether what was used goes together, or else what is wrong and how it would
/// be right.
fn check(used: &[usize]) -> Result<(), (String, String)> {
    if used.contains(&LICENSES) && used.len() > 1 {
        let what = format!(
            "the argument '{}' cannot be used with one or more of the other specified arguments",
            FLAGS[LICENSES].shown()
        );
        return Err((what, "[OPTIONS]".into()));
    }
    let uninstall = used.iter().position(|index| *index == 0);
    let others = || {
        let others = used.iter().copied();
        others.filter(|index| FLAGS[*index].is_for_installing)
    };
    if let (Some(uninstall), Some(first)) = (uninstall, others().next()) {
        let is_first = used.iter().position(|index| *index == first) > Some(uninstall);
        let (this, those): (usize, Vec<usize>) = if is_first {
            (0, others().collect())
        } else {
            (first, vec![0])
        };
        let mut what = format!("the argument '{}' cannot be used with", FLAGS[this].shown());
        match those[..] {
            [other] => {
                let _ = write!(what, " '{}'", FLAGS[other].shown());
            }
            _ => {
                what.push(':');
                for other in &those {
                    let _ = write!(what, "\n  {}", FLAGS[*other].shown());
                }
            }
        }
        let rest: Vec<usize> = used
            .iter()
            .copied()
            .filter(|index| !those.contains(index))
            .collect();
        return Err((what, whole_usage(&rest)));
    }
    if !used.contains(&SILENT) && used.iter().any(|index| FLAGS[*index].needs_silent) {
        let what =
            format!("the following required arguments were not provided:\n  {GREEN}--silent{END}");
        return Err((what, whole_usage(used)));
    }
    Ok(())
}

/// How to use these options.
fn usage(used: &[usize]) -> String {
    let shown = used.iter().map(|index| &FLAGS[*index]);
    let shown = shown.filter(|flag| !matches!(flag.kind, Kind::Value(..)));
    let shown: Vec<_> = shown
        .map(|flag| format!("{BOLD}--{}{END}", flag.name))
        .collect();
    if shown.is_empty() {
        "[OPTIONS]".into()
    } else {
        shown.join(" ")
    }
}

/// The same with what they need.
fn whole_usage(used: &[usize]) -> String {
    let mut used = used.to_vec();
    if !used.contains(&SILENT) && used.iter().any(|index| FLAGS[*index].needs_silent) {
        used.insert(0, SILENT);
    }
    usage(&used)
}

/// All that could be meant.
fn any_of_them() -> String {
    let flags = FLAGS
        .iter()
        .filter(|flag| !matches!(flag.kind, Kind::Help | Kind::Version));
    let flags: Vec<_> = flags.map(|flag| plain(&flag.shown())).collect();
    format!("<{}>", flags.join("|"))
}

/// The option that was probably meant.
fn similar(name: &str) -> Option<usize> {
    let flags = FLAGS.iter().enumerate();
    let flags = flags.map(|(index, flag)| (likeness(name, flag.name), index));
    let likely = flags.filter(|(likeness, _)| *likeness > 0.7);
    let likeliest = likely.max_by(|(one, _), (other, _)| one.total_cmp(other));
    likeliest.map(|(_, index)| index)
}

/// How much two words are the same, from 0 to 1: Jaro's measure.
fn likeness(one: &str, other: &str) -> f64 {
    let (one, other): (Vec<char>, Vec<char>) = (one.chars().collect(), other.chars().collect());
    let far = (one.len().max(other.len()) / 2).saturating_sub(1);
    let mut taken = vec![false; other.len()];
    let mut same = Vec::new();
    for (at, letter) in one.iter().enumerate() {
        let near = at.saturating_sub(far)..(at + far + 1).min(other.len());
        if let Some(place) = near
            .into_iter()
            .find(|&at| !taken[at] && other[at] == *letter)
        {
            taken[place] = true;
            same.push(*letter);
        }
    }
    if same.is_empty() {
        return 0.;
    }
    let theirs = other.iter().zip(taken).filter(|(_, is_taken)| *is_taken);
    let swapped = same
        .iter()
        .zip(theirs)
        .filter(|(one, (other, _))| one != other);
    let (count, swapped) = (same.len() as f64, (swapped.count() / 2) as f64);
    (count / one.len() as f64 + count / other.len() as f64 + (count - swapped) / count) / 3.
}

fn help(program: &str) -> Answer {
    let mut text = format!(
        "Installs the newest veyveytool for the current user, or updates it\n\n\
         {HEADING}Usage:{END} {BOLD}{program}{END} [OPTIONS]\n\n\
         {HEADING}Options:{END}\n"
    );
    for Flag {
        name, help, kind, ..
    } in &FLAGS
    {
        let short = match kind {
            Kind::Value(..) => continue,
            Kind::Switch(_) => "    ".into(),
            Kind::Help => format!("{BOLD}-h{END}, "),
            Kind::Version => format!("{BOLD}-V{END}, "),
        };
        let space = 18 - name.len();
        let _ = writeln!(text, "  {short}{BOLD}--{name}{END}{:space$}{help}", "");
    }
    let is_error = false;
    Answer { text, is_error }
}

fn version() -> Answer {
    let text = concat!("veyveytool-setup ", env!("CARGO_PKG_VERSION"), "\n").into();
    let is_error = false;
    Answer { text, is_error }
}

impl Answer {
    fn exit(self) -> ! {
        let (mut out, mut error);
        let (to, is_terminal): (&mut dyn std::io::Write, bool) = if self.is_error {
            error = std::io::stderr();
            let is_terminal = error.is_terminal();
            (&mut error, is_terminal)
        } else {
            out = std::io::stdout();
            let is_terminal = out.is_terminal();
            (&mut out, is_terminal)
        };
        let text = if is_styled(is_terminal) && shows_styles(self.is_error) {
            self.text
        } else {
            plain(&self.text)
        };
        // There may be nobody to tell.
        let _ = to.write_all(text.as_bytes());
        std::process::exit(if self.is_error { 2 } else { 0 })
    }
}

/// Without the styles.
fn plain(text: &str) -> String {
    let mut parts = text.split('\x1b');
    let mut plain = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        plain.push_str(part.split_once('m').map_or("", |(_, rest)| rest));
    }
    plain
}

/// Whether the user wants colors, by the variables that programs agree on.
fn is_styled(is_terminal: bool) -> bool {
    let is_set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let color = std::env::var("CLICOLOR").ok();
    if is_set("NO_COLOR") {
        return false;
    }
    if std::env::var_os("CLICOLOR_FORCE").is_some_and(|value| value != "0") {
        return true;
    }
    let knows_colors = std::env::var_os("TERM").map_or(cfg!(windows), |term| term != "dumb");
    is_terminal && color.as_deref() != Some("0") && (knows_colors || color.is_some())
}

#[cfg(not(windows))]
fn shows_styles(_: bool) -> bool {
    true
}

/// Has the console understand styles, which it only does when asked.
#[cfg(windows)]
fn shows_styles(is_error: bool) -> bool {
    use windows_sys::Win32::System::Console::{
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle, STD_ERROR_HANDLE,
        STD_OUTPUT_HANDLE, SetConsoleMode,
    };
    let which = if is_error {
        STD_ERROR_HANDLE
    } else {
        STD_OUTPUT_HANDLE
    };
    let mut mode = 0;
    // SAFETY: the calls take any handle, and `mode` outlives them.
    unsafe {
        let handle = GetStdHandle(which);
        GetConsoleMode(handle, &raw mut mode) == 0
            || SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::{Answer, Cli};
    use clap::Parser;

    #[derive(Parser)]
    #[command(name = "veyveytool-setup", version)]
    /// Installs the newest veyveytool for the current user, or updates it.
    struct Clap {
        /// Remove veyveytool, keeping its settings and saves.
        #[arg(long)]
        uninstall: bool,
        /// Work without a window.
        #[arg(long)]
        silent: bool,
        /// Open veyveytool when it is installed.
        #[arg(long, requires = "silent", conflicts_with = "uninstall")]
        open: bool,
        /// Add a desktop shortcut (Windows).
        #[arg(long, conflicts_with = "uninstall")]
        desktop_shortcut: bool,
        /// Replace a veyveytool that came from somewhere else.
        #[arg(long, requires = "silent", conflicts_with = "uninstall")]
        replace: bool,
        /// Print the licences of the software and data in this program.
        #[arg(long, exclusive = true)]
        licenses: bool,
        #[arg(long, hide = true)]
        api: Option<String>,
        #[arg(long, hide = true)]
        repository: Option<String>,
    }

    fn by_clap(args: &[&str]) -> Result<Cli, Answer> {
        let args = ["setup"].iter().chain(args);
        let clap = Clap::try_parse_from(args).map_err(|error| Answer {
            text: error.render().ansi().to_string(),
            is_error: error.use_stderr(),
        })?;
        Ok(Cli {
            uninstall: clap.uninstall,
            silent: clap.silent,
            open: clap.open,
            desktop_shortcut: clap.desktop_shortcut,
            replace: clap.replace,
            licenses: clap.licenses,
            api: clap.api,
            repository: clap.repository,
        })
    }

    #[test]
    fn answers_are_those_of_clap() {
        const ARGS: [&str; 39] = [
            "--uninstall",
            "--silent",
            "--open",
            "--desktop-shortcut",
            "--replace",
            "--licenses",
            "--api",
            "--repository",
            "--help",
            "--version",
            "-h",
            "-V",
            "-Vh",
            "-hx",
            "-x",
            "-xh",
            "-",
            "--",
            "---",
            "",
            "x",
            "é",
            "-é",
            "--é",
            "--api=x",
            "--api=",
            "--api=--open",
            "--api=a=b",
            "--silent=",
            "--open=x",
            "--help=x",
            "--opn",
            "--uninstal",
            "--licences",
            "--desktop=x",
            "--sil",
            "--apis",
            "--reply",
            "--Open",
        ];
        // The same command line in clap says what is right.
        let same = |args: &[&str]| {
            let own = Cli::read("setup", args.iter().map(|arg| (*arg).to_owned()));
            assert_eq!(own, by_clap(args), "{args:?}");
        };
        same(&[]);
        for one in ARGS {
            same(&[one]);
            for two in ARGS {
                same(&[one, two]);
                for three in &ARGS[..27] {
                    same(&[one, two, three]);
                }
            }
        }
        same(&["--silent", "--open", "--replace", "--desktop-shortcut"]);
        same(&["--open", "--replace", "--desktop-shortcut", "--uninstall"]);
        same(&["--replace", "--uninstall", "--open", "--desktop-shortcut"]);
        same(&["--api", "x", "--open", "--uninstall", "--repository=y"]);
    }

    #[test]
    fn styles_go_without_a_terminal() {
        let text = "\x1b[1m\x1b[31merror:\x1b[0m no '\x1b[33m-m\x1b[0m'\n";
        assert_eq!(super::plain(text), "error: no '-m'\n");
        assert_eq!(super::plain("no styles"), "no styles");
    }
}
