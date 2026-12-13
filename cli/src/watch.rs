//! `openui-fframes watch`: the video drawn in a window while its script is still being
//! written.
//!
//! OpenUI Lang arrives on stdin (or, with `--replay`, from a file fed at a model's pace).
//! A reader thread gives every finished line to the streaming parser and sends the program
//! so far to the main thread, which rebuilds the video from it and keeps drawing. The
//! scene being written stands at rest and gains a layer with each statement; once it is
//! written to its end it plays once, with its sound when `--media` has the film's sound
//! files, while the next one arrives. When the text has ended and every scene has played,
//! the whole film plays from the start, in a loop. A program that cannot be drawn is
//! reported on stderr and the last one that could stays on screen.
//!
//! `--dump <folder>` opens no window: each time the program changes, the picture the
//! window would show is written there as a numbered PNG and described in one line on stderr.

use fframes::{FFramesRenderBackend, Previewer, RenderOptions, RgbaFrame};
use fframes_skia_renderer::{SkiaFFramesRenderer, SkiaPipelineConcurrencyPolicy, SkiaPipelineConfig, metal::SkiaMetalCtx};
use openui_fframes::{Format, OpenUiVideo};
use openui_lang::{Parser, StreamingParser, evaluate_program};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};
use winit::platform::pump_events::EventLoopExtPumpEvents;

pub(crate) const USAGE: &str = "usage: openui-fframes watch [--replay <file.openui>] [--cps 300] [--media <folder>] [--scale 0.5] [--dump <folder>]";

/// The frames a second the window is drawn at: the rate of every video of the library.
const FPS: f64 = 30.0;
/// How far into a scene it is shown while it is being written, and where `--dump` takes
/// its picture: by then a scene's entrances have usually played.
const REST_SECONDS: f64 = 3.0;

pub(crate) struct Watch {
    /// A script to feed as if a model were writing it; without it the text comes from stdin.
    replay: Option<PathBuf>,
    /// Characters a second of the replay.
    cps: f64,
    media: Option<PathBuf>,
    scale: f64,
    /// Write pictures to this folder instead of opening a window.
    dump: Option<PathBuf>,
}

impl Watch {
    pub(crate) fn parse(mut args: impl Iterator<Item = String>) -> Option<Watch> {
        let mut watch = Watch { replay: None, cps: 300.0, media: None, scale: 0.5, dump: None };
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "--replay" => watch.replay = Some(args.next()?.into()),
                "--cps" => watch.cps = args.next()?.parse().ok().filter(|cps| *cps > 0.0)?,
                "--media" => watch.media = Some(args.next()?.into()),
                "--scale" => watch.scale = args.next()?.parse().ok().filter(|scale| *scale > 0.0)?,
                "--dump" => watch.dump = Some(args.next()?.into()),
                _ => return None,
            }
        }
        watch.scale = watch.scale.clamp(0.1, 1.0);
        Some(watch)
    }
}

/// The program as far as it has been written.
struct Program {
    /// The evaluated element tree of `root`: what `OpenUiVideo::from_json` reads.
    json: String,
    statements: usize,
    /// Scenes whose statements have arrived.
    scenes: usize,
    /// The last of them that has something to draw, counted from 0.
    newest: Option<usize>,
    /// The text has ended.
    done: bool,
}

impl Program {
    fn new(stream: &mut StreamingParser, text: &str, done: bool) -> Program {
        let parsed = stream.push(text, done);
        let root = evaluate_program(&parsed, &Default::default(), &openui_lang::NoHost).root;
        let root = root.and_then(|root| serde_json::to_value(&root).ok()).unwrap_or_default();
        // The video leaves out scenes that are named but not written yet; so does this count.
        let scenes: Vec<&serde_json::Value> = root["props"]["scenes"].as_array().into_iter().flatten().filter(|scene| !scene.is_null()).collect();
        // A `Scene` is a stack of layers and shows nothing until one arrives; the ready-made
        // scenes (TitleScene, ...) are whole in one statement.
        let drawn = |scene: &&serde_json::Value| scene["typeName"] != "Scene" || scene["props"]["layers"].as_array().is_some_and(|layers| layers.iter().any(|layer| !layer.is_null()));
        Program {
            newest: scenes.iter().rposition(drawn),
            scenes: scenes.len(),
            statements: parsed.meta.statement_count,
            json: if root.is_null() { String::new() } else { root.to_string() },
            done,
        }
    }

    /// The window's title.
    fn status(&self) -> String {
        let plural = |count: usize, word: &str| format!("{count} {word}{}", if count == 1 { "" } else { "s" });
        match (self.done, self.newest) {
            (true, _) => format!("OpenUI watch: complete, {}, {}", plural(self.statements, "statement"), plural(self.scenes, "scene")),
            (false, Some(newest)) => format!("OpenUI watch: streaming… {}, scene {} of {}", plural(self.statements, "statement"), newest + 1, self.scenes),
            (false, None) => format!("OpenUI watch: streaming… {}, no scene yet", plural(self.statements, "statement")),
        }
    }
}

/// Where the text comes from.
enum Input {
    Stdin,
    Replay { text: String, cps: f64 },
}

/// The reader thread: gives the parser every finished line as it arrives and sends on the
/// program so far. Only whole lines go in, so a statement shows once it is written to its
/// end, never as a half-written shader or a cut-off sentence.
struct Reader {
    stream: StreamingParser,
    programs: Sender<Program>,
    /// Text after the last line break: a line still being written.
    line: Vec<u8>,
}

impl Reader {
    fn run(input: Input, programs: Sender<Program>) {
        let library = openui_fframes::script::library();
        let stream = Parser::new(&library.to_json_schema(), Some("Video")).streaming();
        let mut reader = Reader { stream, programs, line: Vec::new() };
        let watched = match input {
            Input::Stdin => reader.stdin(),
            Input::Replay { text, cps } => reader.replay(text.as_bytes(), cps),
        };
        if watched {
            let rest = std::mem::take(&mut reader.line);
            reader.send(&String::from_utf8_lossy(&rest), true);
        }
    }

    /// False once nothing is watching any more.
    fn send(&mut self, text: &str, done: bool) -> bool {
        self.programs.send(Program::new(&mut self.stream, text, done)).is_ok()
    }

    fn feed(&mut self, bytes: &[u8]) -> bool {
        self.line.extend_from_slice(bytes);
        match self.line.iter().rposition(|byte| *byte == b'\n') {
            Some(end) => {
                let lines: Vec<u8> = self.line.drain(..=end).collect();
                self.send(&String::from_utf8_lossy(&lines), false)
            }
            None => true,
        }
    }

    fn stdin(&mut self) -> bool {
        use std::io::Read;
        let mut input = std::io::stdin().lock();
        let mut chunk = [0u8; 4096];
        loop {
            match input.read(&mut chunk) {
                Ok(0) => return true,
                Ok(read) => {
                    if !self.feed(&chunk[..read]) {
                        return false;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => {
                    eprintln!("watch: stdin stopped: {error}");
                    return true;
                }
            }
        }
    }

    fn replay(&mut self, text: &[u8], cps: f64) -> bool {
        let started = Instant::now();
        let mut sent = 0;
        while sent < text.len() {
            let due = ((started.elapsed().as_secs_f64() * cps) as usize).min(text.len());
            if due > sent && !self.feed(&text[sent..due]) {
                return false;
            }
            sent = due;
            std::thread::sleep(Duration::from_millis(15));
        }
        true
    }
}

/// The main thread's end of the reader: the programs worth drawing.
struct Feed {
    programs: Receiver<Program>,
    /// The reader has finished and everything it sent has been taken.
    ended: bool,
    /// What the newest program received says of itself, drawn or not.
    status: String,
    /// The last program handed out, to tell when a new one is no different.
    last: (String, bool),
}

impl Feed {
    /// Notes the program's status; gives it back if it can be drawn and is a change.
    fn accept(&mut self, program: Program) -> Option<Program> {
        self.status = program.status();
        let change = program.newest.is_some() && (program.json != self.last.0 || program.done != self.last.1);
        change.then(|| {
            self.last = (program.json.clone(), program.done);
            program
        })
    }

    /// The newest change that has arrived, without waiting.
    fn latest(&mut self) -> Option<Program> {
        let mut latest = None;
        loop {
            match self.programs.try_recv() {
                Ok(program) => latest = self.accept(program).or(latest),
                Err(TryRecvError::Empty) => return latest,
                Err(TryRecvError::Disconnected) => {
                    self.ended = true;
                    return latest;
                }
            }
        }
    }

    /// The next change, waited for; none once the text has ended.
    fn next(&mut self) -> Option<Program> {
        loop {
            match self.programs.recv() {
                Ok(program) => {
                    if let Some(program) = self.accept(program) {
                        return Some(program);
                    }
                }
                Err(_) => {
                    self.ended = true;
                    return None;
                }
            }
        }
    }
}

/// What to do after a picture.
/// Set when the terminal asks the command to stop (Ctrl-C), so that it ends as it does when
/// its window is closed: the sound stops with it and its temporary files are removed.
static STOPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(unix)]
fn stop_on_signals() {
    extern "C" fn stop(_: i32) {
        STOPPED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    unsafe extern "C" {
        fn signal(signal: i32, handler: extern "C" fn(i32)) -> usize;
    }
    // SIGINT and SIGTERM. Only the flag is set in the handler.
    for number in [2, 15] {
        unsafe { signal(number, stop) };
    }
}

#[cfg(not(unix))]
fn stop_on_signals() {}

enum Step {
    /// The program changed: draw this one.
    Program(Program),
    /// Draw the next frame of the same program.
    Frame,
    Quit,
}

/// Where the pictures go.
enum Screen {
    Window(Box<Window>),
    Dump { folder: PathBuf, written: usize },
}

impl Screen {
    fn step(&mut self, feed: &mut Feed) -> Step {
        match self {
            Screen::Window(window) => {
                if !window.pump() || STOPPED.load(std::sync::atomic::Ordering::Relaxed) {
                    return Step::Quit;
                }
                let program = feed.latest();
                window.title(&feed.status);
                program.map_or(Step::Frame, Step::Program)
            }
            Screen::Dump { .. } => feed.next().map_or(Step::Quit, Step::Program),
        }
    }

    /// Waits for a program to draw; none if the window was closed or the text has ended.
    fn wait(&mut self, feed: &mut Feed) -> Option<Program> {
        loop {
            match self.step(feed) {
                Step::Program(program) => return Some(program),
                Step::Quit => return None,
                Step::Frame => std::thread::sleep(Duration::from_millis(15)),
            }
        }
    }

    fn show(&mut self, frame: &RgbaFrame, note: &str) -> Result<(), String> {
        match self {
            Screen::Window(window) => window.show(frame),
            Screen::Dump { folder, written } => {
                *written += 1;
                let name = format!("{written:04}.png");
                frame.save_png(folder.join(&name)).map_err(|error| format!("cannot write {name}: {error:?}"))?;
                eprintln!("{name}  {note}");
                Ok(())
            }
        }
    }
}

/// The window, drawn into on the CPU: each frame the renderer returns is copied to it.
struct Window {
    events: winit::event_loop::EventLoop<()>,
    app: App,
}

#[derive(Default)]
struct App {
    window: Option<Rc<winit::window::Window>>,
    surface: Option<softbuffer::Surface<Rc<winit::window::Window>, Rc<winit::window::Window>>>,
    /// The size of the pictures shown, to size the window by.
    picture: (u32, u32),
    title: String,
    closed: bool,
    failure: Option<String>,
}

impl winit::application::ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = winit::window::Window::default_attributes().with_title(self.title.as_str()).with_inner_size(winit::dpi::LogicalSize::new(self.picture.0, self.picture.1));
        let surface = event_loop.create_window(attributes).map_err(|error| error.to_string()).and_then(|window| {
            let window = Rc::new(window);
            let context = softbuffer::Context::new(window.clone()).map_err(|error| error.to_string())?;
            let surface = softbuffer::Surface::new(&context, window.clone()).map_err(|error| error.to_string())?;
            Ok((window, surface))
        });
        match surface {
            Ok((window, surface)) => (self.window, self.surface) = (Some(window), Some(surface)),
            Err(error) => (self.failure, self.closed) = (Some(error), true),
        }
    }

    fn window_event(&mut self, _: &winit::event_loop::ActiveEventLoop, _: winit::window::WindowId, event: winit::event::WindowEvent) {
        use winit::event::WindowEvent;
        use winit::keyboard::{Key, NamedKey};
        match event {
            WindowEvent::CloseRequested => self.closed = true,
            WindowEvent::KeyboardInput { event, .. } if event.logical_key == Key::Named(NamedKey::Escape) => self.closed = true,
            _ => {}
        }
    }
}

impl Window {
    fn open(picture: (u32, u32)) -> Result<Window, String> {
        let events = winit::event_loop::EventLoop::new().map_err(|error| error.to_string())?;
        let app = App { picture, title: "OpenUI watch: waiting for the script".into(), ..Default::default() };
        let mut window = Window { events, app };
        // The window is made on the first turn of the event loop.
        if !window.pump() {
            return Err(window.app.failure.take().unwrap_or_else(|| "the window could not be opened".into()));
        }
        Ok(window)
    }

    /// Lets the window answer the system; false once it has been closed.
    fn pump(&mut self) -> bool {
        let status = self.events.pump_app_events(Some(Duration::ZERO), &mut self.app);
        !self.app.closed && !matches!(status, winit::platform::pump_events::PumpStatus::Exit(_))
    }

    fn title(&mut self, title: &str) {
        if self.app.title != title {
            self.app.title = title.into();
            if let Some(window) = &self.app.window {
                window.set_title(title);
            }
        }
    }

    /// Copies the picture to the window, scaled to fit and centred.
    fn show(&mut self, frame: &RgbaFrame) -> Result<(), String> {
        let (Some(window), Some(surface)) = (&self.app.window, &mut self.app.surface) else {
            return Ok(());
        };
        // Another format: give the window its shape.
        if self.app.picture != (frame.width, frame.height) {
            self.app.picture = (frame.width, frame.height);
            let _ = window.request_inner_size(winit::dpi::LogicalSize::new(frame.width, frame.height));
        }
        let size = window.inner_size();
        let (Some(width), Some(height)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(());
        };
        if frame.width == 0 || frame.height == 0 || frame.pixels.len() < (frame.width * frame.height * 4) as usize {
            return Ok(());
        }
        surface.resize(width, height).map_err(|error| error.to_string())?;
        let mut buffer = surface.buffer_mut().map_err(|error| error.to_string())?;
        let (width, height) = (size.width as usize, size.height as usize);
        let (from_width, from_height) = (frame.width as usize, frame.height as usize);
        // The largest picture of the frame's shape that fits the window.
        let zoom = (width as f64 / from_width as f64).min(height as f64 / from_height as f64);
        let (shown_width, shown_height) = (((from_width as f64 * zoom) as usize).clamp(1, width), ((from_height as f64 * zoom) as usize).clamp(1, height));
        let (left, top) = ((width - shown_width) / 2, (height - shown_height) / 2);
        let columns: Vec<usize> = (0..shown_width).map(|x| (x * from_width / shown_width).min(from_width - 1) * 4).collect();
        for (y, row) in buffer.chunks_exact_mut(width).enumerate().take(height) {
            if y < top || y >= top + shown_height {
                row.fill(0);
                continue;
            }
            let line = ((y - top) * from_height / shown_height).min(from_height - 1) * from_width * 4;
            row[..left].fill(0);
            row[left + shown_width..].fill(0);
            // softbuffer's pixels are 0RGB.
            for (pixel, column) in row[left..left + shown_width].iter_mut().zip(&columns) {
                let at = line + column;
                *pixel = (frame.pixels[at] as u32) << 16 | (frame.pixels[at + 1] as u32) << 8 | frame.pixels[at + 2] as u32;
            }
        }
        buffer.present().map_err(|error| error.to_string())
    }
}

/// What the window shows while the text arrives: each scene is played once, from its
/// first frame to its last and with its sound, as soon as it is written to its end, in the
/// film's order. Between two of them the scene being written is shown at rest, gaining a
/// layer with every statement. When the text has ended and every scene has played, the
/// whole film plays in a loop.
struct Show {
    phase: Phase,
    /// When the scene or the film that plays was started.
    since: Instant,
    /// How many scenes have played to their end.
    played: usize,
    /// The time through the film its sound was last started for.
    lap: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// The next scene is still being written.
    Writing,
    Scene(usize),
    Film,
}

impl Show {
    fn new() -> Show {
        Show { phase: Phase::Writing, since: Instant::now(), played: 0, lap: 0 }
    }

    /// The frame to draw now. `written` says whether a scene has all its statements.
    fn frame(&mut self, report: &fframes::TimelineReport, program: &Program, written: impl Fn(usize) -> bool, sound: &mut Option<Sound>) -> usize {
        loop {
            let due = (self.since.elapsed().as_secs_f64() * FPS) as usize;
            match self.phase {
                Phase::Scene(scene) => {
                    let (first, count) = stretch(report, Some(scene));
                    if due < count {
                        return first + due;
                    }
                    self.played = scene + 1;
                    self.phase = Phase::Writing;
                }
                Phase::Film => {
                    let total = report.duration_frames.max(1);
                    if due / total != self.lap {
                        self.lap = due / total;
                        self.hear(sound, None);
                    }
                    return due % total;
                }
                Phase::Writing if written(self.played) => {
                    self.phase = Phase::Scene(self.played);
                    self.hear(sound, Some(self.played));
                    self.since = Instant::now();
                }
                Phase::Writing if program.done && self.played >= report.scenes.len() => {
                    self.phase = Phase::Film;
                    self.lap = 0;
                    self.hear(sound, None);
                    self.since = Instant::now();
                }
                Phase::Writing => {
                    // The scene being written, at a moment its entrances have played; before
                    // anything of it can be drawn, the last frame of the scene before it.
                    return match program.newest {
                        Some(newest) if newest >= self.played => {
                            let (first, count) = stretch(report, Some(self.played));
                            first + ((REST_SECONDS * FPS) as usize).min(count - 1)
                        }
                        _ => {
                            let (first, count) = stretch(report, self.played.checked_sub(1));
                            if self.played == 0 { 0 } else { first + count - 1 }
                        }
                    };
                }
            }
        }
    }

    fn hear(&self, sound: &mut Option<Sound>, part: Option<usize>) {
        if let Some(sound) = sound {
            sound.start(part);
        }
    }
}

/// The frames that play in a loop: a scene to its own end while the text arrives (what
/// follows it is not shown yet, even once it is written), or the whole film.
fn stretch(report: &fframes::TimelineReport, scene: Option<usize>) -> (usize, usize) {
    let total = report.duration_frames;
    match scene.and_then(|scene| report.scenes.get(scene)) {
        Some(this) => {
            let first = this.start_frame.min(total.saturating_sub(1));
            (first, this.end_frame.min(total).saturating_sub(first).max(1))
        }
        None => (0, total),
    }
}

/// The sound of what the window plays: a scene's, or the whole film's (part `None`).
/// Each part is mixed ahead of its turn, in the background, with `openui-fframes audio
/// render`, and played with macOS's `afplay` from the moment its picture starts.
struct Sound {
    media: PathBuf,
    mixes: std::collections::HashMap<Option<usize>, Mix>,
    player: Option<Child>,
}

struct Mix {
    json: PathBuf,
    wav: PathBuf,
    /// The mixing, until it has been waited for.
    job: Option<Child>,
}

impl Sound {
    fn new(media: PathBuf) -> Sound {
        Sound { media, mixes: Default::default(), player: None }
    }

    /// Starts mixing frames `first..first + count` of `program` as the sound of `part`,
    /// once: a part is asked for when it is written to its end.
    fn prepare(&mut self, part: Option<usize>, program: &str, (first, count): (usize, usize)) {
        if self.mixes.contains_key(&part) {
            return;
        }
        let name = part.map_or("film".into(), |scene| format!("scene{scene}"));
        let file = |extension: &str| std::env::temp_dir().join(format!("openui-watch-{}-{name}.{extension}", std::process::id()));
        let (json, wav) = (file("json"), file("wav"));
        let job = std::fs::write(&json, program).ok().and_then(|()| std::env::current_exe().ok()).and_then(|binary| {
            let mut run = Command::new(binary);
            run.args(["audio", "render", &format!("{first}..{}", first + count), "--script"]).arg(&json).arg("--media").arg(&self.media).arg("-o").arg(&wav);
            run_quietly(&mut run)
        });
        if job.is_none() {
            eprintln!("watch: the sound of the {name} could not be mixed; playing without it");
        }
        self.mixes.insert(part, Mix { json, wav, job });
    }

    /// Plays the sound of `part` from its beginning, in place of what was playing.
    fn start(&mut self, part: Option<usize>) {
        self.stop();
        let Some(mix) = self.mixes.get_mut(&part) else {
            return;
        };
        // Usually mixed long before; if not, the picture waits for it.
        if let Some(mut job) = mix.job.take() {
            let _ = job.wait();
        }
        if mix.wav.exists() {
            self.player = run_quietly(Command::new("afplay").arg(&mix.wav));
        }
    }

    fn stop(&mut self) {
        if let Some(mut player) = self.player.take() {
            let _ = player.kill();
            let _ = player.wait();
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.stop();
        for mix in self.mixes.values_mut() {
            if let Some(mut job) = mix.job.take() {
                let _ = job.kill();
                let _ = job.wait();
            }
            let _ = std::fs::remove_file(&mix.json);
            let _ = std::fs::remove_file(&mix.wav);
        }
    }
}

fn run_quietly(command: &mut Command) -> Option<Child> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()
}

/// The frames of a scene on its own: from its entrance to where the next scene starts to
/// come in over it. Without a scene, the whole film.
fn span(report: &fframes::TimelineReport, scene: Option<usize>) -> (usize, usize) {
    let total = report.duration_frames;
    let Some(this) = scene.and_then(|scene| report.scenes.get(scene)) else {
        return (0, total);
    };
    let first = this.start_frame.min(total.saturating_sub(1));
    let next = scene.and_then(|scene| report.scenes.get(scene + 1)).map_or(total, |next| next.start_frame);
    let end = this.end_frame.min(next).min(total);
    (first, end.saturating_sub(first).max(1))
}

pub(crate) fn main(watch: Watch) -> ExitCode {
    match run(watch) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("watch: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(watch: Watch) -> Result<(), String> {
    // As in the other commands: 3D files are read from the folder by name, pictures and
    // sounds through fframes. A picture that is not there is drawn as a placeholder.
    let directory = match &watch.media {
        Some(folder) => {
            openui_fframes::set_media_folder(folder.clone());
            Some(fframes::MediaDirectory::read_folder(folder).map_err(|error| format!("cannot read media folder {}: {error:?}", folder.display()))?)
        }
        None => None,
    };
    let media = match &directory {
        Some(directory) => directory.process_media_source().map_err(|error| format!("cannot load the media: {error:?}"))?,
        None => fframes::DynamicMediaProvider::default(),
    };
    let input = match &watch.replay {
        Some(file) => Input::Replay { text: std::fs::read_to_string(file).map_err(|error| format!("cannot read {}: {error}", file.display()))?, cps: watch.cps },
        None => Input::Stdin,
    };
    openui_fframes::set_draft_scale(watch.scale as f32);

    let mut screen = match &watch.dump {
        Some(folder) => {
            std::fs::create_dir_all(folder).map_err(|error| format!("cannot make {}: {error}", folder.display()))?;
            Screen::Dump { folder: folder.clone(), written: 0 }
        }
        None => {
            let (width, height) = Format::Landscape.size();
            Screen::Window(Box::new(Window::open(((width as f64 * watch.scale) as u32, (height as f64 * watch.scale) as u32))?))
        }
    };

    let (sender, programs) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("openui reader".into()).spawn(move || Reader::run(input, sender)).map_err(|error| error.to_string())?;
    let mut feed = Feed { programs, ended: false, status: String::new(), last: (String::new(), false) };
    let mut show = Show::new();
    stop_on_signals();
    // A dump is pictures only.
    let mut sound = watch.media.clone().filter(|_| watch.dump.is_none()).map(Sound::new);

    let mut next = screen.wait(&mut feed);
    // The video's size is part of its type, so each format has its own copy of `play`; a
    // script that changes its format on the way moves from one to another.
    while let Some(program) = next {
        next = match Format::of(&program.json) {
            Format::Landscape => play::<1920, 1080>(program, &mut screen, &mut feed, &mut show, &mut sound, &media, watch.scale)?,
            Format::Portrait => play::<1080, 1920>(program, &mut screen, &mut feed, &mut show, &mut sound, &media, watch.scale)?,
            Format::Square => play::<1080, 1080>(program, &mut screen, &mut feed, &mut show, &mut sound, &media, watch.scale)?,
        };
    }
    if !feed.ended && watch.dump.is_some() {
        return Err("stopped before the text ended".into());
    }
    Ok(())
}

/// Draws programs of one format, one after another as they arrive. Returns the first
/// program of another format, or none when there is nothing more to do.
fn play<const W: usize, const H: usize>(first: Program, screen: &mut Screen, feed: &mut Feed, show: &mut Show, sound: &mut Option<Sound>, media: &fframes::DynamicMediaProvider, scale: f64) -> Result<Option<Program>, String> {
    let gpu = SkiaMetalCtx::new(W, H).map_err(|error| format!("no GPU context: {error:?}"))?;
    let config = SkiaPipelineConfig { concurrency_policy: SkiaPipelineConcurrencyPolicy::MaxPerformance, ..Default::default() };
    let backend = SkiaFFramesRenderer::new_metal(&gpu, config).map_err(|error| format!("no renderer: {error:?}"))?;
    let mut renderer = backend.frame_renderer().ok_or("no frame renderer")?;
    let dumping = matches!(screen, Screen::Dump { .. });

    let mut program = first;
    // The last program that drew, to go back to when a new one cannot be drawn.
    let mut good: Option<Program> = None;
    loop {
        if Format::of(&program.json).size() != (W, H) {
            return Ok(Some(program));
        }
        // One program: built, then drawn frame after frame until another arrives. Anything
        // that goes wrong in it, a panic in a half-written scene included, ends only this
        // program.
        let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<Step, String> {
            let built = Instant::now();
            let video = OpenUiVideo::<W, H>::from_json(&program.json).map_err(|error| format!("the program does not match the component library: {error}"))?;
            let options = RenderOptions { media: Some(media), load_system_fonts: true, scale_resolution: scale, ..Default::default() };
            let mut previewer = Previewer::new(&video, &options).map_err(|error| format!("{error:?}"))?.with_svgr_rasterizer(backend.svgr_rasterizer());
            let report = previewer.timeline_report();
            if report.duration_frames == 0 {
                return Err("the video has no frames yet".into());
            }
            // A scene has all its statements once a later one has begun, or the text has ended.
            let written = |scene: usize| scene < report.scenes.len() && (program.done || program.newest.is_some_and(|newest| newest > scene));
            if let Some(sound) = sound.as_mut() {
                for scene in (show.played..report.scenes.len()).filter(|scene| written(*scene)) {
                    sound.prepare(Some(scene), &program.json, stretch(&report, Some(scene)));
                }
                if program.done {
                    sound.prepare(None, &program.json, stretch(&report, None));
                }
            }
            let mut shown = false;
            loop {
                let began = Instant::now();
                // A dump shows each change as it comes: the newest scene, at rest.
                let number = if dumping {
                    let (first, count) = span(&report, program.newest);
                    first + ((REST_SECONDS * FPS) as usize).min(count - 1)
                } else {
                    show.frame(&report, &program, written, sound)
                };
                match previewer.render(number.min(report.duration_frames - 1), &mut renderer) {
                    Ok(frame) => {
                        let note = format!("{}; frame {number} of {}, built and drawn in {} ms", program.status(), report.duration_frames, built.elapsed().as_millis());
                        screen.show(&frame, &note)?;
                        shown = true;
                    }
                    // A program that never drew is given up; a single bad frame of one that
                    // did is left out, and the picture before it stays.
                    Err(error) if !shown => return Err(format!("{error:?}")),
                    Err(_) => {}
                }
                match screen.step(feed) {
                    Step::Frame => {}
                    step => return Ok(step),
                }
                // What plays keeps its own time, so a frame that took too long is not waited for.
                if let Some(wait) = Duration::from_secs_f64(1.0 / FPS).checked_sub(began.elapsed()) {
                    std::thread::sleep(wait);
                }
            }
        }));
        let failure = match drawn {
            Ok(Ok(Step::Program(next))) => {
                good = Some(std::mem::replace(&mut program, next));
                continue;
            }
            Ok(Ok(_)) => return Ok(None),
            Ok(Err(error)) => error,
            Err(_) => "the renderer panicked".into(),
        };
        eprintln!("watch: cannot draw the program after {} statements ({failure}); keeping the last good picture", program.statements);
        // The window goes on playing the program before this one; a dump has its picture already.
        program = match good.take().filter(|_| !dumping) {
            Some(good) => good,
            None => match screen.wait(feed) {
                Some(next) => next,
                None => return Ok(None),
            },
        };
    }
}
