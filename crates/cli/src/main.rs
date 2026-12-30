use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Command as Process;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use birdcam_core::download::download;
use birdcam_core::models::{self, MODELS};
use birdcam_core::protocols::novatek::cmd;
use birdcam_core::types::{MediaFile, Mode};
use birdcam_core::{Camera, Confirmed, Options, start_heartbeat};
use clap::{Args, Parser, Subcommand, ValueEnum};

/// Talk to a WiFi bird-feeder / trail camera, locally.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Camera model (see `models`)
    #[arg(long, global = true, env = "BIRDCAM_MODEL", default_value = models::default_model().id)]
    model: String,
    /// Camera IP or host, optionally with :port (default: the model's)
    #[arg(long, global = true, env = "BIRDCAM_HOST")]
    host: Option<String>,
    /// Timeout in seconds for every request (default: per command)
    #[arg(long, global = true)]
    timeout: Option<u64>,
    /// Print each request and reply on stderr
    #[arg(long, global = true)]
    trace: bool,
    /// Machine-readable output
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List the supported camera models
    Models,
    /// List the cameras heard over Bluetooth
    Scan,
    /// Turn a camera's WiFi on, over Bluetooth
    Wake(BleTarget),
    /// Turn a camera's WiFi off, over Bluetooth
    Sleep(BleTarget),
    /// Identity, battery and card
    Status,
    /// Read or change camera settings
    #[command(subcommand)]
    Settings(SettingsCommand),
    /// Switch working mode
    Mode { mode: ModeArg },
    /// Take a photo
    Photo,
    /// Start or stop recording
    Record { state: OnOff },
    /// Set the camera clock to this computer's local time
    SyncClock,
    /// Files on the card
    #[command(subcommand)]
    Files(FilesCommand),
    /// Live view
    #[command(subcommand)]
    Live(LiveCommand),
    /// Keep pinging the camera and report when it goes away
    Watch {
        #[arg(long, default_value_t = 3)]
        interval: u64,
    },
    /// Capture the reply of every read-only command, as test fixtures
    Probe {
        #[arg(default_value = "probe")]
        dir: PathBuf,
    },
    /// Send any command id and print the reply
    Raw {
        cmd: u32,
        #[arg(long, conflicts_with = "str")]
        par: Option<i64>,
        #[arg(long)]
        str: Option<String>,
        #[command(flatten)]
        confirm: Confirm,
    },
    /// Erase the card
    FormatCard(Confirm),
    /// Restore factory settings
    FactoryReset(Confirm),
    /// Rename the camera's WiFi network
    WifiName {
        name: String,
        #[command(flatten)]
        confirm: Confirm,
    },
    /// Change the camera's WiFi password (read from the BIRDCAM_NEW_PASSWORD
    /// variable or typed on stdin, never from the command line)
    WifiPassword(Confirm),
    /// Run the local web app
    Serve {
        /// Loopback address only: the web app has no login
        #[arg(long, default_value = "127.0.0.1:8787")]
        listen: SocketAddr,
        /// Serve the frontend from this folder instead of the built-in copy
        #[arg(long)]
        assets: Option<PathBuf>,
    },
    /// Run a fake camera for development
    Mock {
        #[arg(long, default_value = "127.0.0.1:8254")]
        listen: String,
        #[arg(long)]
        no_range: bool,
        #[arg(long)]
        no_files: bool,
        #[arg(long, default_value_t = 0)]
        delay_ms: u64,
    },
}

#[derive(Args)]
struct BleTarget {
    /// Bluetooth address, needed when several cameras are in range
    #[arg(long, env = "BIRDCAM_BLE")]
    camera: Option<String>,
}

#[derive(Args)]
struct Confirm {
    /// Confirm a destructive operation
    #[arg(long)]
    yes: bool,
}

impl Confirm {
    fn require(&self) -> Result<Confirmed> {
        if !self.yes {
            bail!("this is destructive; repeat with --yes");
        }
        Ok(Confirmed)
    }
}

#[derive(Subcommand)]
enum SettingsCommand {
    /// All settings with current value and choices
    List,
    /// One setting
    Get { key: String },
    /// Change a setting, by choice label or number
    Set { key: String, value: String },
}

#[derive(Subcommand)]
enum FilesCommand {
    List,
    /// Download by name, resuming partial files
    Download {
        names: Vec<String>,
        #[arg(long, conflicts_with = "names")]
        all: bool,
        #[arg(long, default_value = "downloads")]
        dir: PathBuf,
    },
    /// Save the thumbnail of a file
    Thumb {
        name: String,
        out: PathBuf,
    },
    Delete {
        name: String,
        #[command(flatten)]
        confirm: Confirm,
    },
}

#[derive(Subcommand)]
enum LiveCommand {
    /// Print the stream URL
    Url,
    /// Receive for a few seconds with the built-in client and count frames
    Stats {
        #[arg(long, default_value_t = 5)]
        seconds: u64,
    },
    /// Open the stream in ffplay
    Play,
    /// Save one frame as an image (needs ffmpeg, no card required)
    Snapshot { out: PathBuf },
}

#[derive(Clone, Copy, ValueEnum)]
enum ModeArg {
    Photo,
    Video,
    Playback,
}

#[derive(Clone, Copy, ValueEnum)]
enum OnOff {
    Start,
    Stop,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let trace = cli.trace;
    let camera = models::find(&cli.model)?.connect(
        cli.host.as_deref(),
        Options {
            timeout: cli.timeout.map(Duration::from_secs),
            on_exchange: trace.then(|| {
                Box::new(|e: &birdcam_core::Exchange| {
                    let status = e.http_status.map_or("-".into(), |s| s.to_string());
                    let at = e.unix_ms / 1000;
                    eprintln!(
                        "[{at}] > {}\n< {status} in {} ms\n{}",
                        e.url, e.latency_ms, e.body
                    );
                }) as birdcam_core::Sink
            }),
        },
    );
    run(cli, camera)
}

fn run(cli: Cli, camera: Arc<dyn Camera>) -> Result<()> {
    let json = cli.json;
    match cli.command {
        Command::Models => {
            for m in MODELS {
                println!("{:<10} {}  ({})", m.id, m.name, m.default_host);
            }
        }
        Command::Scan => {
            let found = birdcam_ble::scan()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&found)?);
            } else if found.is_empty() {
                println!("no camera heard");
            } else {
                for f in found {
                    let signal = f.rssi.map_or("?".into(), |v| format!("{v} dBm"));
                    println!("{}  {}  {signal}", f.address, f.name);
                }
            }
        }
        Command::Wake(target) => {
            birdcam_ble::set_wifi(true, target.camera.as_deref())?;
            println!("ok; join the camera's WiFi in a few seconds");
        }
        Command::Sleep(target) => {
            birdcam_ble::set_wifi(false, target.camera.as_deref())?;
            println!("ok");
        }
        Command::Status => {
            let info = camera.info()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&info)?);
            } else {
                let show = |v: Option<i64>| v.map_or("?".into(), |v| v.to_string());
                println!("SSID       {}", info.ssid.as_deref().unwrap_or("?"));
                println!("Firmware   {}", info.firmware.as_deref().unwrap_or("?"));
                println!("Battery    {} (raw level)", show(info.battery));
                match info.card_state {
                    Some(0) => println!("Card       none"),
                    state => println!(
                        "Card       state {}, free {}, total {}",
                        show(state),
                        show(info.card_free),
                        show(info.card_total)
                    ),
                }
                println!("Recording  {}", show(info.recording));
            }
        }
        Command::Settings(SettingsCommand::List) => {
            let settings = camera.settings()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&settings)?);
            } else {
                for s in settings {
                    let labels: Vec<_> = s.choices.iter().map(|c| c.label.as_str()).collect();
                    println!(
                        "{:<16} {:<12} [{}]",
                        s.key,
                        s.current_label().unwrap_or("?"),
                        labels.join(", ")
                    );
                }
            }
        }
        Command::Settings(SettingsCommand::Get { key }) => {
            let settings = camera.settings()?;
            let s = settings
                .iter()
                .find(|s| s.key.eq_ignore_ascii_case(&key))
                .with_context(|| format!("unknown setting {key:?}"))?;
            if json {
                println!("{}", serde_json::to_string_pretty(s)?);
            } else {
                println!("{}", s.current_label().unwrap_or("?"));
            }
        }
        Command::Settings(SettingsCommand::Set { key, value }) => {
            camera.set_setting(&key, &value)?;
            println!("ok");
        }
        Command::Mode { mode } => {
            camera.set_mode(match mode {
                ModeArg::Photo => Mode::Photo,
                ModeArg::Video => Mode::Video,
                ModeArg::Playback => Mode::Playback,
            })?;
            println!("ok");
        }
        Command::Photo => {
            camera.take_photo()?;
            println!("ok");
        }
        Command::Record { state } => {
            camera.record(matches!(state, OnOff::Start))?;
            println!("ok");
        }
        Command::SyncClock => {
            camera.sync_clock()?;
            println!("ok");
        }
        Command::Files(command) => files(camera.as_ref(), command, json)?,
        Command::Live(command) => live(&camera, command)?,
        Command::Watch { interval } => {
            let _heartbeat =
                start_heartbeat(camera.clone(), Duration::from_secs(interval.max(1)), |up| {
                    let now = chrono_like_now();
                    println!("{now} camera {}", if up { "connected" } else { "lost" });
                });
            loop {
                std::thread::park();
            }
        }
        Command::Probe { dir } => probe(camera.as_ref(), &dir)?,
        Command::Raw {
            cmd,
            par,
            str,
            confirm,
        } => {
            let confirmed = confirm.yes.then_some(Confirmed);
            println!("{}", camera.raw(cmd, par, str.as_deref(), confirmed)?);
        }
        Command::FormatCard(confirm) => {
            camera.format_card(confirm.require()?)?;
            println!("card formatted");
        }
        Command::FactoryReset(confirm) => {
            camera.factory_reset(confirm.require()?)?;
            println!("factory settings restored");
        }
        Command::WifiName { name, confirm } => {
            camera.set_wifi_name(&name, confirm.require()?)?;
            println!("ok; the camera may need a restart");
        }
        Command::WifiPassword(confirm) => {
            let confirmed = confirm.require()?;
            let password = match std::env::var("BIRDCAM_NEW_PASSWORD") {
                Ok(p) => p,
                Err(_) => {
                    eprint!("New password (visible while typing): ");
                    std::io::stderr().flush()?;
                    let mut line = String::new();
                    std::io::stdin().read_line(&mut line)?;
                    line.trim_end_matches(['\r', '\n']).to_string()
                }
            };
            camera.set_wifi_password(&password, confirmed)?;
            println!("ok; the camera may need a restart");
        }
        Command::Serve { listen, assets } => {
            birdcam_web::serve(camera, listen, assets)?;
        }
        Command::Mock {
            listen,
            no_range,
            no_files,
            delay_ms,
        } => {
            let mock = birdcam_mock::Mock::start(
                &listen,
                birdcam_mock::MockOptions {
                    no_range,
                    no_files,
                    delay: Duration::from_millis(delay_ms),
                },
            )?;
            println!("fake camera on {}", mock.host());
            loop {
                std::thread::park();
            }
        }
    }
    Ok(())
}

fn chrono_like_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!(
        "{:02}:{:02}:{:02}Z",
        secs / 3600 % 24,
        secs / 60 % 60,
        secs % 60
    )
}

fn find(camera: &dyn Camera, name: &str) -> Result<MediaFile> {
    camera
        .files()?
        .into_iter()
        .find(|f| f.name == name)
        .with_context(|| format!("no file named {name:?} on the camera"))
}

fn files(camera: &dyn Camera, command: FilesCommand, json: bool) -> Result<()> {
    match command {
        FilesCommand::List => {
            let files = camera.files()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&files)?);
            } else if files.is_empty() {
                println!("no files");
            } else {
                for f in files {
                    println!(
                        "{:<19}  {:>12}  {}",
                        f.time.as_deref().unwrap_or("?"),
                        f.size.map_or("?".into(), |s| s.to_string()),
                        f.name
                    );
                }
            }
        }
        FilesCommand::Download { names, all, dir } => {
            let files = camera.files()?;
            let wanted: Vec<&MediaFile> = if all {
                files.iter().collect()
            } else {
                names
                    .iter()
                    .map(|n| {
                        files
                            .iter()
                            .find(|f| &f.name == n)
                            .with_context(|| format!("no file named {n:?} on the camera"))
                    })
                    .collect::<Result<_>>()?
            };
            if wanted.is_empty() {
                bail!("nothing to download");
            }
            for file in wanted {
                let path = download(camera, file, &dir, |done| {
                    let total = file.size.unwrap_or(0).max(1);
                    eprint!("\r{}  {}%", file.name, done * 100 / total);
                })?;
                eprintln!();
                println!("{}", path.display());
            }
        }
        FilesCommand::Thumb { name, out } => {
            let file = find(camera, &name)?;
            std::fs::write(&out, camera.thumbnail(&file.path)?)?;
            println!("{}", out.display());
        }
        FilesCommand::Delete { name, confirm } => {
            let confirmed = confirm.require()?;
            let file = find(camera, &name)?;
            camera.delete_file(&file.path, confirmed)?;
            println!("deleted {name}");
        }
    }
    Ok(())
}

fn live(camera: &Arc<dyn Camera>, command: LiveCommand) -> Result<()> {
    let url = camera.live_links()?.video;
    match command {
        LiveCommand::Url => println!("{url}"),
        LiveCommand::Stats { seconds } => stats(&url, seconds)?,
        LiveCommand::Play => {
            let _heartbeat = start_heartbeat(camera.clone(), Duration::from_secs(3), |_| {});
            tool(Process::new("ffplay").args([
                "-loglevel",
                "warning",
                "-rtsp_transport",
                "tcp",
                "-fflags",
                "nobuffer",
                &birdcam_web::checked_stream_url(&url)?,
            ]))?;
        }
        LiveCommand::Snapshot { out } => {
            tool(
                Process::new(birdcam_web::ffmpeg())
                    .args(["-nostdin", "-loglevel", "error", "-y"])
                    .args(["-rtsp_transport", "tcp", "-timeout", "10000000"])
                    .args(["-i", &birdcam_web::checked_stream_url(&url)?])
                    .args(["-frames:v", "1", "-update", "1"])
                    .arg(&out),
            )?;
            println!("{}", out.display());
        }
    }
    Ok(())
}

fn stats(url: &str, seconds: u64) -> Result<()> {
    use birdcam_stream::{Event, LiveStream};
    let (send, receive) = std::sync::mpsc::channel();
    let stream = LiveStream::start(url, move |event| {
        let _ = send.send(match event {
            Event::Format { width, height, .. } => Ok((Some((width, height)), 0, false, 0)),
            Event::Frame {
                data,
                keyframe,
                timestamp,
            } => Ok((None, data.len(), keyframe, timestamp)),
            Event::Failed(reason) => Err(reason),
        });
    })
    .map_err(anyhow::Error::msg)?;
    let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
    let (mut frames, mut keyframes, mut bytes) = (0, 0, 0);
    let (mut last, mut backwards) = (0, 0);
    while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
        let Ok(event) = receive.recv_timeout(left) else {
            break;
        };
        match event.map_err(anyhow::Error::msg)? {
            (Some((width, height)), ..) => println!("format   {width}x{height}"),
            (None, size, key, at) => {
                backwards += usize::from(at < last);
                last = at;
                frames += 1;
                keyframes += usize::from(key);
                bytes += size;
            }
        }
    }
    drop(stream);
    println!(
        "frames   {frames} ({keyframes} key) in {seconds} s, {} kB",
        bytes / 1000
    );
    println!(
        "stream   {:.1} s of video, {backwards} frames out of order",
        last as f64 / 90000.0
    );
    Ok(())
}

fn tool(command: &mut Process) -> Result<()> {
    let name = command.get_program().to_string_lossy().into_owned();
    let status = command
        .status()
        .with_context(|| format!("cannot run {name}; try `nix-shell` in the project folder"))?;
    if !status.success() {
        bail!("{name} failed: {status}");
    }
    Ok(())
}

fn probe(camera: &dyn Camera, dir: &std::path::Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let commands = [
        cmd::FIRMWARE_VERSION,
        cmd::WIFI_INFO,
        cmd::HEARTBEAT,
        cmd::SETTINGS_MENU,
        cmd::CURRENT_VALUES,
        cmd::RECORDING_STATE,
        cmd::BATTERY,
        cmd::CARD_STATE,
        cmd::CARD_FREE,
        cmd::CARD_TOTAL,
        cmd::LIST_FILES,
        cmd::LIVE_LINKS,
    ];
    for c in commands {
        let text = (c == cmd::SETTINGS_MENU).then_some("all");
        match camera.raw(c, None, text, None) {
            Ok(body) => {
                std::fs::write(dir.join(format!("{c}.xml")), body)?;
                println!("{c}  ok");
            }
            Err(e) => println!("{c}  {e}"),
        }
    }
    Ok(())
}
