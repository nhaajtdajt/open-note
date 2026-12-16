use crate::app_settings::AppSettings;
use crate::guid::Guid;
use crate::image_store;
use crate::note::{Note, NoteState};
use crate::note_search;
use crate::palette;
use crate::sys::{equal_ignoring_case_and_accents, read_file, starts_with_in_user_culture, to_lower_invariant, FileError};
use crate::text::{byte_at, decode, len16};
use std::path::{Component, Path, PathBuf, Prefix};

/// What the opennote-ai command needs from the running app.
pub trait AgentNotes {
    fn notes(&self) -> &[Note];
    fn settings(&self) -> &AppSettings;

    /// Absolute path of a picture a note refers to (images/….png), or None.
    fn picture_path(&self, relative_path: &str) -> Option<String>;

    /// Stores a picture file and returns its path for the note text.
    fn save_picture(&mut self, file: &str) -> Result<String, PictureError>;

    /// Creates a note and shows it, without taking the keyboard away from the user.
    fn create(&mut self, heading: &str, text: &str, color: &str) -> Note;

    /// Adds lines at the end of a note (its window shows them at once).
    fn append(&mut self, note: Guid, text: &str);

    /// Saves the user's note style; returns an error message, or None.
    fn save_style(&mut self, style: &str) -> Option<String>;
}

/// Why a picture couldn't be stored.
#[derive(Debug, Clone, PartialEq)]
pub enum PictureError {
    /// Windows can't read it as a picture.
    NotAPicture,
    File(FileError),
}

/// What ends a command early.
enum Stop {
    /// The user or the agent got the command wrong; the message says how to fix it (C#'s AgentException).
    Wrong(String),
    File(FileError),
    Expired,
}

impl From<FileError> for Stop {
    fn from(e: FileError) -> Self {
        Stop::File(e)
    }
}

fn wrong<T>(message: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Wrong(message.into()))
}

/// The opennote-ai command: lets an AI agent on this PC (Claude Code, Codex, Cursor...) read the
/// user's notes and add new ones. Running it with no arguments prints a guide, so a prompt like
/// "run opennote-ai to see how to use it" is all an agent needs. There is no command that deletes
/// or rewrites a note: an agent can only read, create, and add at the end.
pub struct AgentCommands;

pub struct AgentTextInput(Result<String, Stop>);

const COMMAND: &str = AgentCommands::COMMAND;
const MAX_TEXT: usize = 100_000;
const MAX_STYLE: usize = 4_000;
const MAX_PICTURES: usize = 10;
const MAX_PICTURE_BYTES: u64 = 20_000_000;
const PICTURE_EXTENSIONS: [&str; 8] = ["png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff", "webp"];

impl AgentCommands {
    pub const COMMAND: &'static str = "opennote-ai";

    /// How notes are written when the user hasn't described their own style: short, like a real sticky note.
    pub const DEFAULT_STYLE: &'static str = "Write each note like a sticky note, not a document:
- Title: 2 to 5 words that say what the note is about.
- One topic per note, at most about 8 lines and 60 words. If there is more, keep what matters most or split it into a few notes.
- One idea per line, no paragraphs. The most important line first.
- Tasks as \"☐ \" lines that start with a verb; facts as \"• \" lines.
- Keep exact dates, times, numbers, names and links.
- Add a short reason or detail after \" — \" only when it really helps.
- Bold only the key word; red only for deadlines and warnings.
- No greetings, no filler, no repeating the title.";

    /// Runs a command; returns its exit code and what it prints.
    pub fn run(args: &[String], working_directory: &str, host: &mut dyn AgentNotes) -> (i32, String) {
        Self::run_guarded(args, working_directory, host, &|| true)
    }

    pub fn run_guarded(args: &[String], working_directory: &str, host: &mut dyn AgentNotes, active: &dyn Fn() -> bool) -> (i32, String) {
        Self::run_with_input(args, working_directory, host, active, None)
    }

    pub fn input_file(args: &[String]) -> Option<String> {
        let a = Args::new(args.first()?, &args[1..]).ok()?;
        match a.verb.as_str() {
            "new" if a.one("--text").is_none() => a.one("--file").map(str::to_owned),
            "add" if a.words.len() == 1 && a.one("--text").is_none() => a.one("--file").map(str::to_owned),
            "style" if a.words.is_empty() && !a.has("--clear") && a.one("--set").is_none() => a.one("--file").map(str::to_owned),
            _ => None,
        }
    }

    pub fn read_input(file: &str, working_directory: &str) -> AgentTextInput {
        AgentTextInput(read_text_file(file, working_directory))
    }

    pub fn run_with_input(
        args: &[String], working_directory: &str, host: &mut dyn AgentNotes, active: &dyn Fn() -> bool, input: Option<AgentTextInput>,
    ) -> (i32, String) {
        let Some(first) = args.first().filter(|a| !matches!(a.as_str(), "help" | "--help" | "-h" | "/?")) else {
            return (0, Self::guide(host));
        };
        if !host.settings().allow_agents {
            return (3, off(host.settings()));
        }
        let run = || {
            let a = Args::new(first, &args[1..])?;
            let read_input = |file: &str| input.map_or_else(|| read_text_file(file, working_directory), |input| input.0);
            match a.verb.as_str() {
                "list" => list(host, &a),
                "search" => search(host, &a),
                "read" => read(host, &a),
                "new" => new(host, &a, working_directory, active, read_input),
                "add" => add(host, &a, working_directory, active, read_input),
                "style" => style(host, &a, active, read_input),
                verb => wrong(format!("Unknown command \"{verb}\". Run {COMMAND} to see the commands.")),
            }
        };
        match run() {
            Ok(output) => (0, output),
            Err(Stop::Wrong(message)) => (2, message),
            Err(Stop::File(e)) => (1, format!("Open Note couldn't do that: {e}")),
            Err(Stop::Expired) => (1, "Open Note didn't answer in time.".into()),
        }
    }

    // ---------- The guide ----------

    pub fn guide(host: &dyn AgentNotes) -> String {
        let s = host.settings();
        let mut lines: Vec<String> = vec![];
        let mut add = |text: &str| lines.push(text.into());
        add("Open Note: sticky notes on this Windows PC. This command lets you read the user's notes and add new ones.");
        add("A note you create shows up on the user's screen right away.");
        if !s.allow_agents {
            add("");
            add(&off(s));
        }
        add("");
        add(&format!("Commands (run as: {COMMAND} <command>):"));
        add(
            "  list [--archived | --all]       Notes on screen and closed ones, newest first (--archived: the archive; --all: everything).",
        );
        add("  search <words>                  Notes containing every word, archive included (case and accents ignored).");
        add("  read <note>... | read --all     Full text. <note> is the 8-character id from list/search, or the exact title.");
        add("  new --title <title> --text <text> [--image <file>]... [--color <color>]");
        add("                                  Creates a note and shows it.");
        add("  add <note> --text <text> [--image <file>]...");
        add("                                  Adds lines at the end of a note (not a locked one).");
        add("  style                           The user's note style (also below).");
        add("  style --set <text>              Saves the user's note style. Only when the user asks, for example to learn");
        add("                                  it: read --all, describe how they write in a few short lines, then save it.");
        add("  For long text use --file <path> (UTF-8) or --text - (read from stdin) instead of --text <text>.");
        add("  There is no command to delete or rewrite a note, on purpose.");
        add("");
        add("How note text works:");
        add("  - Plain text, one line per item. \"☐ \" (U+2610 and a space) starts a task the user can tick; \"• \" (U+2022) a bullet.");
        add("    Markdown \"- [ ] \", \"- [x] \" and \"- \" lines are turned into these for you.");
        add("  - **bold**, *italic*, and colored text: {red}…{/} (also {orange}, {green}, {blue}, {purple}), {s}struck through{/s}.");
        add("  - Pictures: --image adds a picture file (png, jpg, gif, bmp, tif, webp) on its own line at the end.");
        add("  - A \"![video](…)\" or \"![voice](…)\" line is a video or a voice recording (WAV) the user put there; you can't add those.");
        add("  - Notes are small windows on the desktop: keep them short. Several short notes beat one long one.");
        add(&format!("  - --color: {} (default: the user's usual color).", color_names()));
        add("  - Output is UTF-8. In Windows PowerShell 5.1, if letters look wrong, first run:");
        add("    [Console]::OutputEncoding = [Text.UTF8Encoding]::new()");
        add("");
        add(if s.note_style.trim().is_empty() {
            "The user's note style (Open Note's default; they haven't written their own). Follow it when you write notes:"
        } else {
            "The user's note style, in their own words. Follow it when you write notes:"
        });
        add(current_style(s));
        add("");
        add(&format!("The user's language: {}. Write notes in the language the user writes to you in.", s.native().english_name));
        lines.join("\r\n")
    }

    /// Agents write Markdown lists; notes use their own "☐ " / "☑ " / "• " lines (which the user
    /// can tick and the app understands), and CRLF line ends.
    pub fn normalize_text(text: &str) -> String {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let lines: Vec<String> = text
            .split('\n')
            .map(|line| {
                let line = line.trim_end();
                let body = line.trim_start();
                let indent = &line[..line.len() - body.len()];
                let is = |prefix: &str| starts_with_in_user_culture(body, prefix);
                let after = |count: usize| &body[byte_at(body, count)..];
                if is("- [ ] ") || is("* [ ] ") {
                    format!("{indent}☐ {}", after(6))
                } else if body.get(..6).is_some_and(|b| matches!(b, "- [x] " | "- [X] " | "* [x] " | "* [X] ")) {
                    format!("{indent}☑ {}", after(6))
                } else if is("- ") || is("* ") {
                    format!("{indent}• {}", after(2))
                } else {
                    line.into()
                }
            })
            .collect();
        lines.join("\r\n").trim_matches(['\r', '\n']).into()
    }
}

fn color_names() -> String {
    palette::COLORS.iter().map(|c| c.name).collect::<Vec<_>>().join(", ")
}

fn off(s: &AppSettings) -> String {
    format!(
        "The user has turned off AI agents in Open Note, so no command works. To turn them on: {} → AI agents → \"Let AI agents read and add notes\".",
        s.help_hotkey
    )
}

fn current_style(s: &AppSettings) -> &str {
    match s.note_style.trim() {
        "" => AgentCommands::DEFAULT_STYLE,
        style => style,
    }
}

// ---------- Reading ----------

fn list(host: &dyn AgentNotes, a: &Args) -> Result<String, Stop> {
    a.no_words()?;
    let notes = host.notes().iter().filter(|n| a.has("--all") || (n.state == NoteState::Archived) == a.has("--archived"));
    Ok(describe_all(notes, if a.has("--archived") { "The archive is empty." } else { "No notes." }))
}

fn search(host: &dyn AgentNotes, a: &Args) -> Result<String, Stop> {
    if a.words.is_empty() {
        return wrong(format!("What to look for? Example: {COMMAND} search milk"));
    }
    let query = a.words.join(" ");
    let found = host.notes().iter().filter(|n| note_search::matches(n, &query));
    Ok(describe_all(found, &format!("No note contains \"{query}\".")))
}

fn read(host: &dyn AgentNotes, a: &Args) -> Result<String, Stop> {
    let mut notes: Vec<&Note> = vec![];
    if a.has("--all") {
        notes = newest(host.notes().iter());
    } else if a.words.is_empty() {
        return wrong(format!("Which note? Give its id or title (see {COMMAND} list), or --all."));
    }
    for word in a.words.iter().filter(|_| !a.has("--all")) {
        let note = find(host, word)?;
        if !notes.iter().any(|n| std::ptr::eq(*n, note)) {
            notes.push(note);
        }
    }
    if notes.is_empty() {
        return Ok("No notes.".into());
    }
    let mut out = String::new();
    for n in notes {
        if !out.is_empty() {
            out += "\r\n\r\n";
        }
        out += &format!("=== {}\r\n", describe(n));
        for line in n.text.split('\n') {
            let text = line.trim_end_matches('\r');
            match image_store::image_line(text) {
                Some(path) => out += &image_store::line(&host.picture_path(path).unwrap_or(path.into())),
                None => out += text,
            }
            out += "\r\n";
        }
    }
    Ok(out.trim_end().into())
}

fn newest<'a>(notes: impl Iterator<Item = &'a Note>) -> Vec<&'a Note> {
    let mut list: Vec<&Note> = notes.collect();
    list.sort_by_key(|n| std::cmp::Reverse(n.modified_utc.ticks));
    list
}

fn describe_all<'a>(notes: impl Iterator<Item = &'a Note>, none: &str) -> String {
    let list = newest(notes);
    if list.is_empty() {
        none.into()
    } else {
        list.into_iter().map(describe).collect::<Vec<_>>().join("\n")
    }
}

/// "3f2a9c1b  "Title"  (on screen, edited 2026-11-07 17:52, important)".
fn describe(n: &Note) -> String {
    let state = match n.state {
        NoteState::Visible => "on screen",
        NoteState::Archived => "archived",
        NoteState::Hidden | NoteState::Undefined(_) => "closed",
    };
    let mut facts = format!("{state}, edited {}", n.modified_utc.to_local_time().to_minute_string());
    if n.is_important {
        facts += ", important";
    }
    if n.is_locked {
        facts += ", locked";
    }
    format!("{}  \"{}\"  ({facts})", short_id(n), n.title())
}

fn short_id(n: &Note) -> String {
    n.id.to_n()[..8].into()
}

/// A note by id (8 characters, or at least 4) or by its exact title (case and accents ignored).
fn find<'a>(host: &'a dyn AgentNotes, key: &str) -> Result<&'a Note, Stop> {
    let k = key.trim();
    let id = k.to_ascii_lowercase();
    let by_id: Vec<&Note> = host.notes().iter().filter(|n| len16(k) >= 4 && n.id.to_n().starts_with(&id)).collect();
    if let [note] = by_id[..] {
        return Ok(note);
    }
    let by_title: Vec<&Note> = host.notes().iter().filter(|n| equal_ignoring_case_and_accents(&n.title(), k)).collect();
    if let [note] = by_title[..] {
        return Ok(note);
    }
    let mut several = by_id;
    for note in by_title {
        if !several.iter().any(|n| std::ptr::eq(*n, note)) {
            several.push(note);
        }
    }
    if several.len() > 1 {
        return wrong(format!("\"{key}\" matches several notes; use the id:\n{}", describe_all(several.into_iter(), "")));
    }
    wrong(format!("No note \"{key}\". Use {COMMAND} list or {COMMAND} search to find its id."))
}

// ---------- Writing ----------

fn new(
    host: &mut dyn AgentNotes, a: &Args, cwd: &str, active: &dyn Fn() -> bool, read: impl FnOnce(&str) -> Result<String, Stop>,
) -> Result<String, Stop> {
    let title = a.one("--title").map_or_else(|| a.words.join(" "), str::to_owned);
    let title = title.trim();
    let text = body(a, read)?;
    let color = match a.one("--color") {
        Some(name) => note_color(name)?.to_owned(),
        None => host.settings().default_color.clone(),
    };
    if title.is_empty() && text.is_empty() && a.all("--image").next().is_none() {
        return wrong("Nothing to write: give --title, --text, --file or --image.");
    }
    let body = join(text, &save_pictures(host, a, cwd, active)?);
    active().then_some(()).ok_or(Stop::Expired)?;
    let note = host.create(title, &body, &color);
    Ok(format!("Created note {} \"{}\". It is on the user's screen now.", short_id(&note), note.title()))
}

fn add(
    host: &mut dyn AgentNotes, a: &Args, cwd: &str, active: &dyn Fn() -> bool, read: impl FnOnce(&str) -> Result<String, Stop>,
) -> Result<String, Stop> {
    let [word] = &a.words[..] else {
        return wrong(format!("Which note? Example: {COMMAND} add 3f2a9c1b --text \"☐ Call Minh\""));
    };
    let note = find(host, word)?;
    let (id, shown) = (note.id, short_id(note));
    if note.is_locked {
        return wrong(format!("\"{}\" is locked: the user doesn't want it changed. Create a new note instead.", note.title()));
    }
    let text = body(a, read)?;
    if text.is_empty() && a.all("--image").next().is_none() {
        return wrong("Nothing to add: give --text, --file or --image.");
    }
    let body = join(text, &save_pictures(host, a, cwd, active)?);
    active().then_some(()).ok_or(Stop::Expired)?;
    host.append(id, &body);
    let title = host.notes().iter().find(|n| n.id == id).map(Note::title).unwrap_or_default();
    Ok(format!("Added to note {shown} \"{title}\"."))
}

fn style(host: &mut dyn AgentNotes, a: &Args, active: &dyn Fn() -> bool, read: impl FnOnce(&str) -> Result<String, Stop>) -> Result<String, Stop> {
    a.no_words()?;
    let style = if a.has("--clear") {
        String::new()
    } else if let Some(text) = a.one("--set") {
        text.into()
    } else if let Some(file) = a.one("--file") {
        read(file)?
    } else {
        return Ok(current_style(host.settings()).into());
    };
    let style = style.replace("\r\n", "\n");
    let style = style.trim();
    if len16(style) > MAX_STYLE {
        return wrong(format!("The style is {} characters; keep it under {MAX_STYLE} (a few short lines).", len16(style)));
    }
    active().then_some(()).ok_or(Stop::Expired)?;
    if let Some(error) = host.save_style(style) {
        return wrong(error);
    }
    Ok(if style.is_empty() { "Cleared: Open Note's default style is used again." } else { "Saved the user's note style." }.into())
}

/// The text to write, from --text or --file, in the note's own format.
fn body(a: &Args, read: impl FnOnce(&str) -> Result<String, Stop>) -> Result<String, Stop> {
    let text = match (a.one("--text"), a.one("--file")) {
        (Some(text), _) => text.into(),
        (None, Some(file)) => read(file)?,
        (None, None) => String::new(),
    };
    if len16(&text) > MAX_TEXT {
        return wrong(format!("The text is {} characters; a note holds at most {MAX_TEXT}. Split it into several notes.", len16(&text)));
    }
    Ok(AgentCommands::normalize_text(&text))
}

fn read_text_file(name: &str, cwd: &str) -> Result<String, Stop> {
    let path = full_path(name, cwd)?;
    let Some(length) = file_length(&path) else { return wrong(format!("No file {}.", path.display())) };
    // Keep a big log or binary from reading more than a note can hold.
    if length > 3 * MAX_TEXT as u64 + 3 {
        let (name, kb) = (file_name(&path), length / 1024);
        return wrong(format!("{name} is too big for a note ({kb} KB); a note holds at most {MAX_TEXT} characters."));
    }
    Ok(decode(&read_file(&path)?))
}

fn save_pictures(host: &mut dyn AgentNotes, a: &Args, cwd: &str, active: &dyn Fn() -> bool) -> Result<Vec<String>, Stop> {
    if a.all("--image").count() > MAX_PICTURES {
        return wrong(format!("At most {MAX_PICTURES} pictures at a time."));
    }
    // Check them all before storing any, so a bad one doesn't leave half a note.
    let paths = a.all("--image").map(|f| full_path(f, cwd)).collect::<Result<Vec<_>, _>>()?;
    for path in &paths {
        let name = file_name(path);
        let Some(length) = file_length(path) else { return wrong(format!("No picture file {}.", path.display())) };
        let extension = name.rsplit_once('.').map_or("", |(_, e)| e).to_ascii_lowercase();
        if !PICTURE_EXTENSIONS.contains(&extension.as_str()) {
            return wrong(format!("{name} isn't a picture Open Note can show (png, jpg, gif, bmp, tif, webp)."));
        }
        if length > MAX_PICTURE_BYTES {
            return wrong(format!("{name} is larger than 20 MB."));
        }
    }
    let mut saved = vec![];
    for path in &paths {
        active().then_some(()).ok_or(Stop::Expired)?;
        match host.save_picture(&path.to_string_lossy()) {
            Ok(relative) => saved.push(relative),
            Err(PictureError::File(e)) => return Err(Stop::File(e)),
            Err(PictureError::NotAPicture) => return wrong(format!("{} couldn't be read as a picture.", file_name(path))),
        }
    }
    Ok(saved)
}

fn file_length(path: &Path) -> Option<u64> {
    path.metadata().ok().filter(|m| m.is_file()).map(|m| m.len())
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// `Path.GetFullPath(name, cwd)`.
fn full_path(name: &str, cwd: &str) -> Result<PathBuf, Stop> {
    let base = if cwd.is_empty() { std::env::current_dir().unwrap_or_default() } else { cwd.into() };
    if name.is_empty() {
        return Ok(base);
    }
    let mut path = Path::new(name);
    let mut on_drive = PathBuf::new();
    let mut parts = path.components();
    if let (Some(Component::Prefix(prefix)), false) = (parts.next(), path.has_root()) {
        if let Prefix::Disk(drive) = prefix.kind() {
            // "D:file": in the folder when it is on that drive, else at the drive's root.
            let same = matches!(base.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(d) if d.eq_ignore_ascii_case(&drive)));
            if !same {
                on_drive.push(format!("{}:\\", drive as char));
            }
            on_drive.push(parts.as_path());
            path = &on_drive;
        }
    }
    let joined = base.join(path);
    std::path::absolute(&joined).map_err(|e| Stop::File(FileError::new(&e, &joined)))
}

fn join(text: String, pictures: &[String]) -> String {
    let text = Some(text).filter(|t| !t.is_empty());
    text.into_iter().chain(pictures.iter().map(|p| image_store::line(p))).collect::<Vec<_>>().join("\r\n")
}

fn note_color(name: &str) -> Result<&'static str, Stop> {
    let wanted = name.replace([' ', '-'], "");
    match palette::COLORS.iter().find(|c| c.name.replace(' ', "").eq_ignore_ascii_case(&wanted)) {
        Some(color) => Ok(color.hex),
        None => wrong(format!("No color \"{name}\". Colors: {}.", color_names())),
    }
}

// ---------- Arguments ----------

struct Args {
    verb: String,
    words: Vec<String>,
    values: Vec<(String, String)>,
    flags: Vec<String>,
}

impl Args {
    fn new(verb: &str, rest: &[String]) -> Result<Args, Stop> {
        let mut a = Args { verb: to_lower_invariant(verb), words: vec![], values: vec![], flags: vec![] };
        let mut rest = rest.iter();
        while let Some(x) = rest.next() {
            match x.as_str() {
                "--title" | "--text" | "--file" | "--image" | "--color" | "--set" => match rest.next() {
                    Some(value) => a.values.push((x.clone(), value.clone())),
                    None => return wrong(format!("{x} needs a value after it.")),
                },
                "--all" | "--archived" | "--clear" => a.flags.push(x.clone()),
                _ if starts_with_in_user_culture(x, "--") => {
                    return wrong(format!("Unknown option {x}. Run {COMMAND} to see the commands."));
                }
                _ => a.words.push(x.clone()),
            }
        }
        Ok(a)
    }

    fn has(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }

    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.values.iter().filter(move |v| v.0 == name).map(|v| v.1.as_str())
    }

    /// The last one given.
    fn one<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        self.all(name).last()
    }

    fn no_words(&self) -> Result<(), Stop> {
        match self.words.first() {
            Some(word) => wrong(format!("Unexpected \"{word}\". Run {COMMAND} to see the commands.")),
            None => Ok(()),
        }
    }
}
