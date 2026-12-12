#[cfg(all(
    not(test),
    feature = "dynamic-linking",
    any(target_os = "macos", target_os = "linux"), not(target_feature = "crt-static"),
))]
use fframes_dylib as _;
use fframes::{EncoderOptions, FFramesRenderBackend, Previewer, RenderOptions, cli};
use fframes_skia_renderer::{
    SkiaFFramesRenderer, SkiaPipelineConcurrencyPolicy, SkiaPipelineConfig,
    metal::SkiaMetalCtx,
};
use openui_fframes::{Format, OpenUiVideo};
use fframes::cli::clap; // the derive below expands to `clap::...`
use std::process::ExitCode;

mod lang;
mod live;
mod watch;

use live::Live;

/// Flags of this video next to the standard ones of `fframes::cli` (render, frame, strip,
/// inspect, audio, ...). Run `cargo run --release -- --help`.
#[derive(Debug, clap::Args)]
struct VideoArgs {
    /// The parsed script: the element tree OpenUI's parser wrote (`openui-fframes openui parse` writes one).
    #[arg(long, default_value = "film.json", global = true)]
    script: std::path::PathBuf,
    /// Folder with this video's pictures, clips, sounds and fonts. Defaults to the script's
    /// path with `.media` in place of `.json`.
    #[arg(long, global = true)]
    media: Option<std::path::PathBuf>,
}

fn main() -> ExitCode {
    // `openui-fframes library` prints the component library for OpenUI: signatures for the
    // model prompt and the JSON Schema for the parser.
    if std::env::args().nth(1).as_deref() == Some("library") {
        let library = openui_fframes::script::library();
        println!("{}", serde_json::json!({ "spec": library.to_spec(), "schema": library.to_json_schema() }));
        return ExitCode::SUCCESS;
    }

    // `openui-fframes openui ... [--library file]`: OpenUI Lang itself (prompt, parse, stream,
    // merge), for the video library or any other.
    if std::env::args().nth(1).as_deref() == Some("openui") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        let library = args.iter().position(|arg| arg == "--library").and_then(|at| args.get(at + 1));
        return lang::main(args.first().map_or("", String::as_str), library.map(String::as_str));
    }

    // `openui-fframes watch [--replay film.openui --cps 300] [--media folder] [--scale 0.5]
    // [--dump folder]`: a window that draws the video while its OpenUI Lang is still being
    // written, read from stdin or replayed from a file at a model's pace. With --dump, the
    // picture after each change is written to a folder instead.
    if std::env::args().nth(1).as_deref() == Some("watch") {
        return match watch::Watch::parse(std::env::args().skip(2)) {
            Some(watch) => watch::main(watch),
            None => {
                eprintln!("{}", watch::USAGE);
                ExitCode::FAILURE
            }
        };
    }

    // `openui-fframes live --script x.json --from 3 --to 9`: the studio's live preview.
    let mode = if std::env::args().nth(1).as_deref() == Some("live") {
        match Live::parse(std::env::args().skip(2)) {
            Some(live) => Mode::Live(live),
            None => {
                eprintln!("usage: openui-fframes live --script <json> [--media <folder>] [--from <seconds>] [--to <seconds>] [--scale 0.5] [--quality 72] [--once]");
                return ExitCode::FAILURE;
            }
        }
    } else {
        Mode::Cli(Box::new(cli::parse::<VideoArgs>()))
    };
    let (path, media) = match &mode {
        Mode::Cli(args) => (args.app.script.clone(), args.app.media.clone()),
        Mode::Live(live) => (live.script.clone(), live.media.clone()),
    };
    let path = &path;
    let json = match std::fs::read_to_string(path) {
        Ok(json) => json,
        Err(error) => {
            eprintln!("Cannot read script {}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    };
    // A `.openui` file is OpenUI Lang source; anything else is the element tree as JSON.
    let json = if path.extension().is_some_and(|extension| extension == "openui") {
        match openui_fframes::json_from_openui(&json) {
            Ok(json) => json,
            Err(error) => {
                eprintln!("Script {}: {error}", path.display());
                return ExitCode::FAILURE;
            }
        }
    } else {
        json
    };
    // The video's size is part of its type, so each format runs its own copy of `run`.
    match Format::of(&json) {
        Format::Landscape => run::<1920, 1080>(&json, path, media, mode),
        Format::Portrait => run::<1080, 1920>(&json, path, media, mode),
        Format::Square => run::<1080, 1080>(&json, path, media, mode),
    }
}

enum Mode {
    Cli(Box<cli::Cli<VideoArgs>>),
    Live(Live),
}

fn run<const W: usize, const H: usize>(json: &str, path: &std::path::Path, media: Option<std::path::PathBuf>, mode: Mode) -> ExitCode {
    // Models and panoramas for 3D scenes are read straight from the media folder, while the
    // script is being read.
    openui_fframes::set_media_folder(media.clone().unwrap_or_else(|| path.with_extension("media")));
    if let Mode::Live(live) = &mode {
        openui_fframes::set_draft_scale(live.scale as f32);
    }
    let video = match OpenUiVideo::<W, H>::from_json(json) {
        Ok(video) => video,
        Err(error) => {
            eprintln!("Script {} does not match the component library: {error}", path.display());
            return ExitCode::FAILURE;
        }
    };
    // Pictures are generated just before a render, so they are read from a folder now
    // rather than embedded when the program is built.
    let folder = media.unwrap_or_else(|| path.with_extension("media"));
    let directory = match folder.is_dir().then(|| fframes::MediaDirectory::read_folder(&folder)) {
        Some(Ok(directory)) => Some(directory),
        Some(Err(error)) => {
            eprintln!("Cannot read media folder {}: {error:?}", folder.display());
            return ExitCode::FAILURE;
        }
        None => None,
    };
    let runtime_media = match directory.as_ref().map(|directory| directory.process_media_source()) {
        Some(Ok(provider)) => provider,
        Some(Err(error)) => {
            eprintln!("Cannot load media from {}: {error:?}", folder.display());
            return ExitCode::FAILURE;
        }
        None => fframes::DynamicMediaProvider::default(),
    };
    let gpu = SkiaMetalCtx::new(W, H).expect("GPU context");
    let config = SkiaPipelineConfig { concurrency_policy: SkiaPipelineConcurrencyPolicy::MaxPerformance, ..Default::default() };
    let args = match mode {
        Mode::Cli(args) => *args,
        Mode::Live(live) => {
            let backend = SkiaFFramesRenderer::new_metal(&gpu, config).expect("skia renderer");
            let options = RenderOptions { media: Some(&runtime_media), load_system_fonts: true, scale_resolution: live.scale.clamp(0.1, 1.0), ..Default::default() };
            let played = Previewer::new(&video, &options).map_err(|error| format!("{error:?}")).and_then(|previewer| {
                let mut previewer = previewer.with_svgr_rasterizer(backend.svgr_rasterizer());
                let mut renderer = backend.frame_renderer().ok_or("no frame renderer")?;
                live.play(&mut previewer, &mut renderer)
            });
            return match played {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("Live preview stopped: {error}");
                    ExitCode::FAILURE
                }
            };
        }
    };

    cli::new(
        &video,
        RenderOptions {
            media: Some(&runtime_media),
            // The rounded text font and the colour emoji font come from macOS.
            load_system_fonts: true,
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("libx264"),
                codec_params: Some(&[("crf", "20"), ("preset", "medium"), ("tune", "animation")]),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .args(args)
    // Frame previews (frame, strip, onion) render with the same Skia backend.
    .backend(
        SkiaFFramesRenderer::new_metal(&gpu, config).expect("skia renderer"),
    )
    // `preview` opens the real-time GPU player.
    .preview(fframes_native_player::cli_preview)
    .run()
}
