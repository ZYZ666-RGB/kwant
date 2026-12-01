//! Looking inside videos for `read_attachment` (video-drop-073 V5) and `watch_video`
//! (watch-videos A1): ffprobe for length, size and codec; then one ffmpeg pass for the frames,
//! laid out on at most two storyboard sheets (or up to six full frames from a part asked for with
//! `from`/`to`); then one pass that takes out the sound as 16 kHz mono and measures its silence,
//! for the transcript (`super::watch_video`).
//!
//! The file is untrusted media, so ffmpeg is held short:
//! - input is the blob path (`file:<data>/attachments/xx/<sha>`), never the name the user gave;
//! - the demuxer is forced from the sniffed type (`-f mov -enable_drefs 0`, or `-f matroska`), so
//!   no format probing, no playlists, no external data references; `-protocol_whitelist file`;
//! - `-max_pixels` refuses frames with absurd dimensions, `-threads 2`, `ffmpeg -nostdin` (ffprobe
//!   has no such flag: it gets a closed stdin like ffmpeg);
//! - an empty environment, its own session and process group, `nice 10`, `RLIMIT_FSIZE` and
//!   `RLIMIT_CORE` 0, as the git reader (`dev::git`), plus a 2 GB memory cap (`RLIMIT_AS`) on
//!   Linux only: macOS can't lower it, so there it is tried and skipped;
//! - output only into a fresh temp dir that is removed however the read ends;
//! - one deadline ([`READ_SECS`]) for the whole read (probe, frames, sheets and sound); on it the
//!   process group is killed;
//! - at most two video reads at once.
//!
//! Without ffmpeg/ffprobe the bot gets the size and [`NO_FFMPEG`].
//!
//! The Mac app and the Docker image ship their own (packaging/ffmpeg: pinned, LGPL, only the formats
//! read here); [`tools`] takes the Mac app's before anything on PATH or from Homebrew.

use serde_json::{json, Value};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt};

/// Longest a whole video read (probe, frames, sheets and sound) may take. 30 s: a 60 s clip took
/// 3.5 s for its frames on the shared server, and up to 10 s under load (impl.md).
pub const READ_SECS: u64 = 30;
/// The line a bot gets when the server has no ffmpeg.
pub const NO_FFMPEG: &str = "Install ffmpeg on the server to let bots look inside videos.";
/// Windows (0.7.6 beta): ffmpeg can't be held short there (no setsid, nice or rlimits), so bots
/// get the size and this line instead.
pub const NOT_ON_WINDOWS: &str = "Looking inside videos is not available on Windows yet.";
/// Why a read stopped when ffmpeg or ffprobe couldn't be started.
const NO_START: &str = "ffmpeg couldn't start on this server.";
const MAX_FRAMES: usize = 6;
/// Longest side of a frame the bot gets.
const FRAME_EDGE: u32 = 1280;
/// Largest frame returned (the `read_attachment` image cap).
const MAX_FRAME_BYTES: u64 = 5 * 1024 * 1024;
/// Frames bigger than this many pixels aren't decoded (8K is 33 MP).
const MAX_PIXELS: &str = "40000000";
/// No file ffmpeg writes may pass this.
#[cfg(unix)]
const OUT_FSIZE: u64 = 16 * 1024 * 1024;
/// Address space for one ffmpeg/ffprobe.
#[cfg(unix)]
const MAX_AS: u64 = 2 * 1024 * 1024 * 1024;
/// Most ffprobe JSON read.
const MAX_PROBE_OUT: usize = 256 * 1024;
/// Video reads at once: decoding is CPU- and memory-heavy, and the server is small.
static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// Where ffprobe and ffmpeg live.
#[derive(Debug, Clone)]
pub struct Tools {
    pub ffprobe: PathBuf,
    pub ffmpeg: PathBuf,
}

fn is_executable(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

/// The folder of the Mac app's own executable (`….app/Contents/MacOS`), where the app ships its
/// ffmpeg and ffprobe (`externalBin` in apps/mac/tauri.macos.conf.json). `None` for any other
/// executable: a `kwnt` on PATH, the Linux packages, the Docker image (which has them on PATH).
pub fn app_bundle_dir(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    let is_app = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && app.extension().is_some_and(|e| e.eq_ignore_ascii_case("app"));
    (is_app && macos.is_absolute()).then(|| macos.to_path_buf())
}

/// Both tools from `bundled` (the app's own pair, see [`app_bundle_dir`]) when both are there, else
/// from the absolute directories of `path_var`, then `extra` (a Mac app's PATH lacks Homebrew).
/// `None` unless both are found.
pub fn find_tools(bundled: Option<&Path>, path_var: Option<&OsStr>, extra: &[&Path]) -> Option<Tools> {
    let exe = if cfg!(windows) { ".exe" } else { "" };
    if let Some(dir) = bundled.filter(|d| d.is_absolute()) {
        let (ffprobe, ffmpeg) = (dir.join(format!("ffprobe{exe}")), dir.join(format!("ffmpeg{exe}")));
        // Only as a pair: never the app's ffprobe with some other ffmpeg
        if is_executable(&ffprobe) && is_executable(&ffmpeg) {
            return Some(Tools { ffprobe, ffmpeg });
        }
    }
    let mut dirs: Vec<PathBuf> = path_var.map(|p| std::env::split_paths(p).collect()).unwrap_or_default();
    dirs.extend(extra.iter().map(|p| p.to_path_buf()));
    // A relative entry ("." or "") would pick up a program from wherever the server runs
    dirs.retain(|d| d.is_absolute());
    let find = |name: &str| dirs.iter().map(|d| d.join(format!("{name}{exe}"))).find(|p| is_executable(p));
    Some(Tools { ffprobe: find("ffprobe")?, ffmpeg: find("ffmpeg")? })
}

/// The server's ffmpeg, if it has one: the Mac app's own first.
pub fn tools() -> Option<Tools> {
    let bundled = std::env::current_exe().ok().as_deref().and_then(app_bundle_dir);
    find_tools(
        bundled.as_deref(),
        std::env::var_os("PATH").as_deref(),
        &[Path::new("/opt/homebrew/bin"), Path::new("/usr/local/bin"), Path::new("/opt/local/bin"), Path::new("/usr/bin")],
    )
}

/// What ffprobe says about a video.
#[derive(Debug, Default, PartialEq)]
pub struct Info {
    pub duration: Option<f64>,
    /// As shown: width and height swapped for a video recorded on its side.
    pub width: Option<u64>,
    pub height: Option<u64>,
    pub codec: Option<String>,
    pub fps: Option<f64>,
    pub audio: Option<String>,
}

fn ratio(s: &str) -> Option<f64> {
    let (n, d) = s.split_once('/')?;
    let (n, d) = (n.trim().parse::<f64>().ok()?, d.trim().parse::<f64>().ok()?);
    (d > 0.0 && n > 0.0).then(|| n / d)
}

/// The facts in ffprobe's JSON; `None` without a video stream.
pub fn parse_probe(out: &[u8]) -> Option<Info> {
    let v: Value = serde_json::from_slice(out).ok()?;
    let streams = v["streams"].as_array()?;
    let video = streams.iter().find(|s| s["codec_type"] == "video")?;
    let mut info = Info {
        duration: v["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok()).filter(|d| d.is_finite() && *d > 0.0),
        width: video["width"].as_u64().filter(|w| *w > 0),
        height: video["height"].as_u64().filter(|h| *h > 0),
        codec: video["codec_name"].as_str().map(|c| c.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(24).collect()),
        fps: video["avg_frame_rate"].as_str().and_then(ratio).filter(|f| *f < 1000.0),
        audio: streams
            .iter()
            .find(|s| s["codec_type"] == "audio")
            .map(|a| a["codec_name"].as_str().unwrap_or("yes").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(24).collect()),
    };
    let rotation = video["side_data_list"]
        .as_array()
        .and_then(|l| l.iter().find_map(|d| d["rotation"].as_f64()))
        .or_else(|| video["tags"]["rotate"].as_str().and_then(|r| r.parse::<f64>().ok()))
        .unwrap_or(0.0);
    if (rotation.abs() - 90.0).abs() < 1.0 || (rotation.abs() - 270.0).abs() < 1.0 {
        std::mem::swap(&mut info.width, &mut info.height);
    }
    Some(info)
}

/// `m:ss.s` (or `h:mm:ss`).
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0);
    if s >= 3600.0 {
        let t = s as u64;
        return format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60);
    }
    let m = (s / 60.0).floor();
    format!("{}:{:04.1}", m as u64, s - m * 60.0)
}

pub fn human_size(size: i64) -> String {
    let s = size.max(0) as f64;
    if s >= 1024.0 * 1024.0 {
        format!("{:.1} MB", s / 1024.0 / 1024.0)
    } else {
        format!("{} KB", ((s + 1023.0) / 1024.0).floor() as u64)
    }
}

fn summary(info: &Info) -> String {
    let mut parts = vec![match info.duration {
        Some(d) => format!("Duration {}", clock(d)),
        None => "Duration unknown".to_string(),
    }];
    if let (Some(w), Some(h)) = (info.width, info.height) {
        parts.push(format!("{w}×{h}"));
    }
    if let Some(c) = &info.codec {
        parts.push(c.clone());
    }
    if let Some(f) = info.fps {
        parts.push(if (f - f.round()).abs() < 0.01 { format!("{} fps", f.round() as u64) } else { format!("{f:.2} fps") });
    }
    parts.push(match &info.audio {
        Some(a) => format!("audio {a}"),
        None => "no audio".to_string(),
    });
    parts.join(" · ")
}

/// Frames on a whole clip's storyboard.
pub const MAX_STORY: usize = 12;
/// Frames on one storyboard sheet.
const SHEET_MAX: usize = 6;
/// Longest side of one storyboard frame.
const STORY_EDGE: u32 = 640;
/// A clip up to this long gets about a frame a second, without looking for cuts.
const SHORT_SECS: f64 = 12.0;
/// Longer than this (or when the full pass runs out of time), only key frames are decoded.
const FULL_DECODE_SECS: f64 = 90.0;
/// ffmpeg's scene score above which a frame counts as a cut.
const SCENE: f64 = 0.3;
/// Most frames one storyboard pass may write before the picks.
const MAX_CANDIDATES: usize = 40;
/// Most sound sent for one video (watch-videos A2).
pub const MAX_AUDIO_SECS: f64 = 600.0;
/// Less sound than this in the part listened to counts as none.
const MIN_SOUND_SECS: f64 = 0.25;
/// Largest audio file kept for the transcript (10 min at 48 kbit/s is about 3.6 MB).
const MAX_AUDIO_BYTES: u64 = 15 * 1024 * 1024;
/// Largest metadata file read back from ffmpeg.
const MAX_META_BYTES: u64 = 256 * 1024;

/// The part of a video asked for, in seconds from its start.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Span {
    pub from: Option<f64>,
    pub to: Option<f64>,
}

impl Span {
    pub fn is_whole(&self) -> bool {
        self.from.is_none() && self.to.is_none()
    }
}

/// `from`/`to` as a real part of the video, or a plain sentence why not. `None` is the whole
/// video. Without a known length, `to` defaults to `from` + 6 s.
pub fn resolve_span(duration: Option<f64>, span: Span) -> Result<Option<(f64, f64)>, String> {
    if span.is_whole() {
        return Ok(None);
    }
    let bad = "from and to are seconds from the start of the video, 0 or more, like from 12 and to 18.".to_string();
    let ok = |t: Option<f64>| t.is_none_or(|t| t.is_finite() && t >= 0.0);
    if !ok(span.from) || !ok(span.to) {
        return Err(bad);
    }
    let from = span.from.unwrap_or(0.0);
    let mut to = span.to.or(duration).unwrap_or(from + MAX_FRAMES as f64);
    if let Some(d) = duration {
        if from >= d {
            return Err(format!("The video is only {} long, so there's nothing at {}. Give a from before the end.", clock(d), clock(from)));
        }
        to = to.min(d);
    }
    if to <= from {
        return Err("to has to be after from.".into());
    }
    Ok(Some((from, to)))
}

/// How one ffmpeg pass picks frames: from `first`, one per `step` seconds (counted from `first`,
/// so cuts in between don't shift them), plus cuts at least `scene_gap` after the last frame.
#[derive(Debug, Clone, PartialEq)]
pub struct FramePlan {
    /// The part asked for (`from`, `to`); `None` for the whole video.
    pub span: Option<(f64, f64)>,
    /// Seconds from the start of the decoded part.
    pub first: f64,
    pub step: f64,
    pub scene_gap: Option<f64>,
    /// Frames the bot gets.
    pub max: usize,
    /// Longest side of a frame.
    pub edge: u32,
    /// Decode only key frames (a long clip): fast, but they fall where the encoder put them.
    pub keyframes: bool,
}

impl FramePlan {
    /// The evenly spaced times asked for, in seconds from the start of the video (cuts come on
    /// top of these, and the picks drop some when there are more than `max`).
    pub fn times(&self) -> Vec<f64> {
        let base = self.span.map_or(0.0, |s| s.0);
        (0..self.max).map(|i| base + self.first + self.step * i as f64).collect()
    }

    /// Whole video: a storyboard; part: full frames.
    pub fn storyboard(&self) -> bool {
        self.span.is_none()
    }
}

/// The frames to take. A whole clip up to 12 s: about one a second. Longer: 12 evenly spaced,
/// plus scene cuts (at most half the board), key frames only past 90 s. Unknown length: one a
/// second from the start, up to 12. A part (`from`/`to`): up to 6 full frames, about one a second.
pub fn plan(duration: Option<f64>, span: Option<(f64, f64)>) -> FramePlan {
    if let Some((from, to)) = span {
        let len = to - from;
        let n = (len.ceil() as usize).clamp(1, MAX_FRAMES);
        let step = len / n as f64;
        return FramePlan {
            span,
            first: step / 2.0,
            step,
            scene_gap: None,
            max: n,
            edge: FRAME_EDGE,
            keyframes: len > FULL_DECODE_SECS,
        };
    }
    let story = |first, step, max, scene_gap, keyframes| FramePlan { span: None, first, step, scene_gap, max, edge: STORY_EDGE, keyframes };
    match duration {
        None => story(0.5, 1.0, MAX_STORY, None, false),
        Some(d) if d <= SHORT_SECS => {
            let n = (d.floor() as usize).clamp(1, MAX_STORY);
            let step = d / n as f64;
            story(step / 2.0, step, n, None, false)
        }
        Some(d) => {
            let step = d / MAX_STORY as f64;
            story(step / 2.0, step, MAX_STORY, Some(step / 2.0), d > FULL_DECODE_SECS)
        }
    }
}

/// ffmpeg's `select` expression for a plan.
fn select_expr(p: &FramePlan) -> String {
    let (f, s) = (p.first, p.step.max(0.001));
    let even = format!("gt(floor((t-{f:.3})/{s:.3}),floor((prev_selected_t-{f:.3})/{s:.3}))");
    let next = match p.scene_gap {
        Some(g) => format!("{even}+gt(scene,{SCENE})*gte(t-prev_selected_t,{g:.3})"),
        None => even,
    };
    format!("if(isnan(prev_selected_t),gte(t,{f:.3}),{next})")
}

/// `(time, scene score)` per frame written, from `metadata=mode=print`.
fn parse_picked(s: &str) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("frame:") {
            let t = rest.split_whitespace().find_map(|w| w.strip_prefix("pts_time:")).and_then(|t| t.parse::<f64>().ok());
            out.push((t.filter(|t| t.is_finite()).unwrap_or(f64::NAN), 0.0));
        } else if let Some(v) = line.strip_prefix("lavfi.scene_score=") {
            if let Some(last) = out.last_mut() {
                last.1 = v.trim().parse::<f64>().ok().filter(|v| v.is_finite()).unwrap_or(0.0);
            }
        }
    }
    out
}

/// Which of the frames written to keep, in time order: all when they fit; else the strongest cuts
/// (at most half) and an even spread of the rest.
pub fn pick_frames(cands: &[(f64, f64)], max: usize) -> Vec<usize> {
    if cands.len() <= max {
        return (0..cands.len()).collect();
    }
    let mut keep: Vec<usize> = (0..cands.len()).filter(|&i| cands[i].1 > SCENE).collect();
    keep.sort_by(|a, b| cands[*b].1.total_cmp(&cands[*a].1));
    keep.truncate(max / 2);
    let rest: Vec<usize> = (0..cands.len()).filter(|i| !keep.contains(i)).collect();
    let want = (max - keep.len()).min(rest.len());
    keep.extend((0..want).map(|k| rest[k * rest.len() / want]));
    keep.sort_unstable();
    keep
}

/// Frames per sheet: one sheet up to 6, else two near-equal ones.
fn sheets(n: usize) -> Vec<usize> {
    match n {
        0 => vec![],
        n if n <= SHEET_MAX => vec![n],
        n => vec![n.div_ceil(2), n / 2],
    }
}

/// Columns × rows for a sheet of `k` frames.
fn grid(k: usize) -> (usize, usize) {
    let cols = match k {
        0..=3 => k.max(1),
        4 => 2,
        _ => 3,
    };
    (cols, k.div_ceil(cols))
}

/// Seconds of silence `silencedetect` printed, within a part `len` seconds long (a silence still
/// open at the end runs to the end).
fn silent_secs(s: &str, len: f64) -> f64 {
    let mut total = 0.0;
    let mut open: Option<f64> = None;
    for line in s.lines() {
        if let Some(v) = line.strip_prefix("lavfi.silence_start=") {
            open = v.trim().parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v.max(0.0));
        } else if let Some(v) = line.strip_prefix("lavfi.silence_end=") {
            if let (Some(a), Some(b)) = (open.take(), v.trim().parse::<f64>().ok().filter(|v| v.is_finite())) {
                total += (b.min(len) - a).max(0.0);
            }
        }
    }
    if let Some(a) = open {
        total += (len - a).max(0.0);
    }
    total
}

/// What the sound of the part looked at is, for the transcript step.
#[derive(Debug, PartialEq)]
pub enum Sound {
    /// Not looked at (the read stopped before, or the caller didn't ask).
    NotRead,
    /// The video has no audio track.
    NoTrack,
    /// An audio track with no sound above -50 dB.
    Silent,
    /// The part is longer than [`MAX_AUDIO_SECS`]; its length.
    TooLong(f64),
    /// The audio couldn't be taken out; a plain reason.
    Unread(&'static str),
    /// 16 kHz mono AAC (m4a) of the part, starting `offset` seconds into the video.
    Audio { m4a: Vec<u8>, offset: f64, secs: f64 },
}

/// A video looked at: MCP content blocks, whether it is an error, and its sound.
#[derive(Debug)]
pub struct Watched {
    pub blocks: Vec<Value>,
    pub is_error: bool,
    pub sound: Sound,
}

/// The input options for the sniffed type: the demuxer is never guessed from the bytes.
fn input_opts(mime: &str) -> Vec<&'static str> {
    let mut o = vec!["-protocol_whitelist", "file"];
    if mime == "video/webm" {
        o.extend(["-f", "matroska"]);
    } else {
        o.extend(["-f", "mov", "-enable_drefs", "0"]);
    }
    o.extend(["-max_pixels", MAX_PIXELS]);
    o
}

#[derive(Debug, PartialEq)]
enum RunError {
    Timeout,
    /// It ran and failed (or wrote too much): blame the file.
    Failed,
    /// It never started (missing, not executable, missing libraries, a limit refused): blame
    /// the server, not the file.
    Spawn,
}

/// A temp dir removed when dropped, however the read ends.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn read_capped<R: AsyncRead + Unpin>(r: Option<R>, cap: usize) -> Result<Vec<u8>, RunError> {
    let Some(mut r) = r else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        let n = r.read(&mut buf).await.map_err(|_| RunError::Failed)?;
        if n == 0 {
            return Ok(out);
        }
        if out.len() + n > cap {
            return Err(RunError::Failed);
        }
        out.extend_from_slice(&buf[..n]);
    }
}

/// Runs one ffmpeg/ffprobe as described in the module docs; its stdout on success.
async fn run(bin: &Path, args: &[OsString], cwd: &Path, until: Instant) -> Result<Vec<u8>, RunError> {
    let left = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or(RunError::Timeout)?;
    let mut cmd = tokio::process::Command::new(bin);
    cmd.args(args)
        .env_clear()
        .env("LC_ALL", "C")
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(unix)]
    // SAFETY: setsid(2), nice(2), setrlimit(2) and signal(2) are async-signal-safe and touch no
    // memory of this process
    unsafe {
        cmd.pre_exec(|| {
            // Its own process group, so a timeout kills everything it started
            libc::setsid();
            libc::nice(10);
            let limit = |res, cap: u64| {
                let lim = libc::rlimit { rlim_cur: cap as libc::rlim_t, rlim_max: cap as libc::rlim_t };
                libc::setrlimit(res, &lim)
            };
            // Required everywhere, as in dev::git: no ffmpeg runs without them
            for (res, cap) in [(libc::RLIMIT_FSIZE, OUT_FSIZE), (libc::RLIMIT_CORE, 0)] {
                if limit(res, cap) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            // The memory cap is required on Linux, where RLIMIT_AS is enforced. macOS rejects
            // lowering it (EINVAL; Darwin maps it to RSS and doesn't enforce it), and Mac is the
            // main platform, so elsewhere it is best-effort: a refusal must not stop every video
            // read. The 20 s deadline, -max_pixels and -threads 2 still bound the work there.
            #[cfg(target_os = "linux")]
            if limit(libc::RLIMIT_AS, MAX_AS) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            #[cfg(not(target_os = "linux"))]
            let _ = limit(libc::RLIMIT_AS, MAX_AS);
            libc::signal(libc::SIGXFSZ, libc::SIG_DFL);
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|_| RunError::Spawn)?;
    let mut group = crate::drivers::cli::ProcessGroup::of(&child);
    let out = child.stdout.take();
    let work = async {
        let out = read_capped(out, MAX_PROBE_OUT).await?;
        let status = child.wait().await.map_err(|_| RunError::Failed)?;
        Ok::<_, RunError>((out, status))
    };
    let (out, status) = tokio::time::timeout(left, work).await.map_err(|_| RunError::Timeout)??;
    group.disarm();
    if status.success() {
        Ok(out)
    } else {
        Err(RunError::Failed)
    }
}

fn file_arg(blob: &Path) -> OsString {
    let mut a = OsString::from("file:");
    a.push(blob.as_os_str());
    a
}

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

/// A small file ffmpeg wrote, as text (empty when missing or too big).
async fn read_small(path: &Path, cap: u64) -> String {
    match tokio::fs::metadata(path).await {
        Ok(m) if m.len() <= cap => tokio::fs::read(path).await.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default(),
        _ => String::new(),
    }
}

/// A JPEG ffmpeg wrote, if it is one and not too big.
async fn read_jpeg(path: &Path) -> Option<Vec<u8>> {
    let meta = tokio::fs::metadata(path).await.ok()?;
    if meta.len() == 0 || meta.len() > MAX_FRAME_BYTES {
        return None;
    }
    tokio::fs::read(path).await.ok().filter(|b| b.starts_with(&[0xFF, 0xD8, 0xFF]))
}

/// One decode pass that writes the plan's frames into `sub` (`f01.jpg`…) and lists them as
/// `(time in the video, scene score, file)`. `-fps_mode` is ffmpeg 5.1+; an older one gets
/// `-vsync 0`, the same thing.
async fn frame_pass(tools: &Tools, mime: &str, input: &OsString, sub: &Path, p: &FramePlan, until: Instant) -> Result<Vec<(f64, f64, PathBuf)>, RunError> {
    let cap = if p.scene_gap.is_some() { MAX_CANDIDATES } else { p.max };
    let vf = format!(
        "select='{}',metadata=mode=add:key=kwnt:value=1,metadata=mode=print:file=picked.txt,\
         scale=w='min({e},iw)':h='min({e},ih)':force_original_aspect_ratio=decrease",
        select_expr(p),
        e = p.edge
    );
    let mut last = RunError::Failed;
    for (n, sync) in [["-fps_mode", "passthrough"], ["-vsync", "0"]].iter().enumerate() {
        let dir = sub.join(format!("p{n}"));
        tokio::fs::create_dir_all(&dir).await.map_err(|_| RunError::Failed)?;
        let mut args = os(&["-nostdin", "-v", "error", "-hide_banner", "-threads", "2"]);
        args.extend(os(&input_opts(mime)));
        if p.keyframes {
            args.extend(os(&["-skip_frame", "nokey"]));
        }
        if let Some((a, b)) = p.span {
            args.extend(os(&["-ss", &format!("{a:.3}"), "-t", &format!("{:.3}", b - a)]));
        }
        args.push("-i".into());
        args.push(input.clone());
        args.extend(os(&["-map", "0:v:0", "-an", "-sn", "-dn", "-vf", &vf]));
        args.extend(os(sync));
        args.extend(os(&["-frames:v", &cap.to_string(), "-q:v", "5", "-f", "image2", "-y", "f%02d.jpg"]));
        match run(&tools.ffmpeg, &args, &dir, until).await {
            Ok(_) => {
                let base = p.span.map_or(0.0, |s| s.0);
                let times = p.times();
                let picked = parse_picked(&read_small(&dir.join("picked.txt"), MAX_META_BYTES).await);
                return Ok(picked
                    .iter()
                    .enumerate()
                    .map(|(i, (t, score))| {
                        let t = if t.is_nan() { times.get(i).copied().unwrap_or(base) } else { base + t.max(0.0) };
                        (t, *score, dir.join(format!("f{:02}.jpg", i + 1)))
                    })
                    .filter(|(_, _, f)| f.is_file())
                    .collect());
            }
            Err(RunError::Failed) => last = RunError::Failed,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

/// The plan's frames: one pass; a long whole clip whose full pass runs past half the time left
/// tries again with key frames only.
async fn take_frames(tools: &Tools, mime: &str, input: &OsString, dir: &Path, p: &FramePlan, until: Instant) -> Result<Vec<(f64, f64, PathBuf)>, RunError> {
    let fallback = p.storyboard() && p.scene_gap.is_some() && !p.keyframes;
    let first_until = if fallback {
        let left = until.saturating_duration_since(Instant::now());
        Instant::now() + left / 2
    } else {
        until
    };
    match frame_pass(tools, mime, input, &dir.join("a"), p, first_until).await {
        Err(RunError::Timeout) if fallback => {
            let keys = FramePlan { keyframes: true, ..p.clone() };
            frame_pass(tools, mime, input, &dir.join("b"), &keys, until).await
        }
        r => r,
    }
}

/// Lays the picked frames out on at most two sheets (`tile`); `None` if ffmpeg can't (frames of
/// different sizes, say), and the caller sends them one by one.
async fn tile_sheets(tools: &Tools, dir: &Path, frames: &[PathBuf], until: Instant) -> Option<Vec<Vec<u8>>> {
    let sheet_dir = dir.join("s");
    tokio::fs::create_dir_all(&sheet_dir).await.ok()?;
    for (i, f) in frames.iter().enumerate() {
        tokio::fs::rename(f, sheet_dir.join(format!("c{i:02}.jpg"))).await.ok()?;
    }
    let mut out = Vec::new();
    let mut start = 0;
    for k in sheets(frames.len()) {
        let (cols, rows) = grid(k);
        let name = format!("sheet{start:02}.jpg");
        let mut args = os(&["-nostdin", "-v", "error", "-hide_banner", "-threads", "2", "-protocol_whitelist", "file", "-f", "image2"]);
        args.extend(os(&["-framerate", "1", "-start_number", &start.to_string(), "-i", "c%02d.jpg"]));
        args.extend(os(&["-vf", &format!("trim=end_frame={k},tile={cols}x{rows}:padding=4:color=white")]));
        args.extend(os(&["-frames:v", "1", "-q:v", "5", "-update", "1", "-y", &name]));
        run(&tools.ffmpeg, &args, &sheet_dir, until).await.ok()?;
        out.push(read_jpeg(&sheet_dir.join(&name)).await?);
        start += k;
    }
    Some(out)
}

/// [`Sound::TooLong`] when a part of `len` seconds is over the per-video cap
/// ([`MAX_AUDIO_SECS`]); a part of exactly the cap is still transcribed.
fn over_audio_cap(len: f64) -> Option<Sound> {
    (len > MAX_AUDIO_SECS).then_some(Sound::TooLong(len))
}

/// Takes out the part's audio as 16 kHz mono AAC and measures its silence in the same pass.
async fn listen(tools: &Tools, mime: &str, input: &OsString, dir: &Path, part: (f64, f64), until: Instant) -> Sound {
    let (from, to) = part;
    let len = to - from;
    if let Some(too_long) = over_audio_cap(len) {
        return too_long;
    }
    let dir = dir.join("audio");
    if tokio::fs::create_dir_all(&dir).await.is_err() {
        return Sound::Unread("there was no room to take out its sound");
    }
    let mut args = os(&["-nostdin", "-v", "error", "-hide_banner", "-threads", "2"]);
    args.extend(os(&input_opts(mime)));
    if from > 0.0 {
        args.extend(os(&["-ss", &format!("{from:.3}")]));
    }
    args.extend(os(&["-t", &format!("{len:.3}"), "-i"]));
    args.push(input.clone());
    args.extend(os(&[
        "-map",
        "0:a:0",
        "-vn",
        "-sn",
        "-dn",
        "-ac",
        "1",
        "-ar",
        "16000",
        "-af",
        "silencedetect=n=-50dB:d=0.5,ametadata=mode=print:file=silence.txt",
        "-c:a",
        "aac",
        "-b:a",
        "48k",
        "-f",
        "mp4",
        "-y",
        "audio.m4a",
    ]));
    match run(&tools.ffmpeg, &args, &dir, until).await {
        Ok(_) => {}
        Err(RunError::Timeout) => return Sound::Unread("taking out its sound took too long"),
        Err(RunError::Failed) => return Sound::Unread("ffmpeg couldn't read its sound"),
        Err(RunError::Spawn) => return Sound::Unread("ffmpeg couldn't start on this server"),
    }
    let silent = silent_secs(&read_small(&dir.join("silence.txt"), MAX_META_BYTES).await, len);
    if len - silent < MIN_SOUND_SECS {
        return Sound::Silent;
    }
    let path = dir.join("audio.m4a");
    match tokio::fs::metadata(&path).await {
        Ok(m) if m.len() > 0 && m.len() <= MAX_AUDIO_BYTES => match tokio::fs::read(&path).await {
            Ok(m4a) => Sound::Audio { m4a, offset: from, secs: len },
            Err(_) => Sound::Unread("ffmpeg couldn't read its sound"),
        },
        _ => Sound::Unread("ffmpeg couldn't read its sound"),
    }
}

/// `read_attachment` and `watch_video` for a video: what it is, a storyboard (or a part's frames)
/// and its sound for the transcript step. The slot and the temp folder are gone when this returns.
pub async fn watch(name: &str, mime: &str, size: i64, blob: &Path, tmp_parent: &Path, span: Span) -> Watched {
    if cfg!(windows) {
        let t = format!("{name} is a video ({mime}, {}). {NOT_ON_WINDOWS}", human_size(size));
        return Watched { blocks: vec![json!({"type": "text", "text": t})], is_error: false, sound: Sound::NotRead };
    }
    describe_with(tools(), name, mime, size, blob, tmp_parent, Duration::from_secs(READ_SECS), span).await
}

#[allow(clippy::too_many_arguments)]
pub async fn describe_with(
    tools: Option<Tools>,
    name: &str,
    mime: &str,
    size: i64,
    blob: &Path,
    tmp_parent: &Path,
    limit: Duration,
    span: Span,
) -> Watched {
    let text = |t: String, is_error: bool| Watched { blocks: vec![json!({"type": "text", "text": t})], is_error, sound: Sound::NotRead };
    let label = format!("{name} ({mime}, {})", human_size(size));
    let Some(tools) = tools else {
        return text(format!("{name} is a video ({mime}, {}). {NO_FFMPEG}", human_size(size)), false);
    };
    let Ok(_slot) = SLOTS.acquire().await else {
        return text(format!("Couldn't look inside {label}: the server is shutting down."), true);
    };
    let until = Instant::now() + limit;
    let dir = tmp_parent.join(format!("video-{}", uuid::Uuid::new_v4()));
    if tokio::fs::create_dir_all(&dir).await.is_err() {
        return text(format!("Couldn't look inside {label}: no room for a temp folder."), true);
    }
    let dir = TempDir(dir);
    let input = file_arg(blob);

    let mut probe = os(&["-v", "error", "-hide_banner"]);
    probe.extend(os(&input_opts(mime)));
    probe.extend(os(&[
        "-show_entries",
        "format=duration:stream=codec_type,codec_name,width,height,avg_frame_rate:stream_side_data=rotation:stream_tags=rotate",
        "-of",
        "json",
    ]));
    probe.push(input.clone());
    let info = match run(&tools.ffprobe, &probe, &dir.0, until).await.map(|o| parse_probe(&o)) {
        Ok(Some(info)) => info,
        Ok(None) | Err(RunError::Failed) => return text(format!("Couldn't look inside {label}: ffmpeg can't read it (it may be cut off or damaged)."), true),
        Err(RunError::Timeout) => return text(format!("Couldn't look inside {label}: reading it took longer than {} seconds.", limit.as_secs()), true),
        Err(RunError::Spawn) => return text(format!("Couldn't look inside {label}: {NO_START}"), true),
    };
    let part = match resolve_span(info.duration, span) {
        Ok(p) => p,
        Err(why) => return text(format!("--- {label} ---\n{}\n{why}", summary(&info)), true),
    };
    let plan = plan(info.duration, part);

    let (taken, stop) = match take_frames(&tools, mime, &input, &dir.0, &plan, until).await {
        Ok(t) => (t, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let keep = pick_frames(&taken.iter().map(|(t, s, _)| (*t, *s)).collect::<Vec<_>>(), plan.max);
    let taken: Vec<(f64, PathBuf)> = keep.into_iter().map(|i| (taken[i].0, taken[i].2.clone())).collect();

    let mut head = format!("--- {label} ---\n{}", summary(&info));
    let mut images: Vec<(Option<String>, Vec<u8>)> = Vec::new();
    if let Some((a, b)) = part {
        for (t, f) in &taken {
            if let Some(bytes) = read_jpeg(f).await {
                images.push((Some(format!("frame {} at {}", images.len() + 1, clock(*t))), bytes));
            }
        }
        if !images.is_empty() {
            head.push_str(&format!("\n{} from {} to {}:", count(images.len(), "frame"), clock(a), clock(b)));
        }
    } else if !taken.is_empty() {
        let files: Vec<PathBuf> = taken.iter().map(|(_, f)| f.clone()).collect();
        let times: Vec<f64> = taken.iter().map(|(t, _)| *t).collect();
        match tile_sheets(&tools, &dir.0, &files, until).await {
            Some(sheets) => {
                head.push_str(&storyboard_line(&times));
                images.extend(sheets.into_iter().map(|s| (None, s)));
            }
            None => {
                // Couldn't tile: the frames themselves, under their times (from where they are now)
                for (i, t) in times.iter().enumerate() {
                    let moved = dir.0.join("s").join(format!("c{i:02}.jpg"));
                    let f = if moved.is_file() { moved } else { files[i].clone() };
                    if let Some(bytes) = read_jpeg(&f).await {
                        images.push((Some(format!("frame {} at {}", images.len() + 1, clock(*t))), bytes));
                    }
                }
                if !images.is_empty() {
                    head.push_str(&format!("\n{}:", count(images.len(), "frame")));
                }
            }
        }
    }
    if images.is_empty() {
        head.push_str(&match stop {
            Some(RunError::Timeout) => format!("\nNo frames: making them took longer than {} seconds.", limit.as_secs()),
            Some(RunError::Spawn) => format!("\nNo frames: {NO_START}"),
            _ => "\nNo frames could be taken from it.".to_string(),
        });
    }

    let sound = match (&info.audio, stop) {
        (None, _) => Sound::NoTrack,
        // ffmpeg can't start: listening can't either
        (Some(_), Some(RunError::Spawn)) => Sound::Unread("ffmpeg couldn't start on this server"),
        (Some(_), _) => {
            let whole = (0.0, info.duration.unwrap_or(MAX_AUDIO_SECS));
            listen(&tools, mime, &input, &dir.0, part.unwrap_or(whole), until).await
        }
    };
    drop(dir);

    use base64::Engine;
    let mut blocks = vec![json!({"type": "text", "text": head})];
    for (caption, bytes) in images {
        if let Some(c) = caption {
            blocks.push(json!({"type": "text", "text": c}));
        }
        blocks.push(json!({"type": "image", "data": base64::engine::general_purpose::STANDARD.encode(bytes), "mimeType": "image/jpeg"}));
    }
    Watched { blocks, is_error: false, sound }
}

fn count(n: usize, what: &str) -> String {
    if n == 1 {
        format!("1 {what}")
    } else {
        format!("{n} {what}s")
    }
}

/// The storyboard's text: how to read the sheets and each frame's time.
fn storyboard_line(times: &[f64]) -> String {
    let parts = sheets(times.len());
    let mut s = format!(
        "\nStoryboard: {} on {}. Read each sheet left to right, top to bottom.",
        count(times.len(), "frame"),
        count(parts.len(), "sheet")
    );
    let mut i = 0;
    for (n, k) in parts.iter().enumerate() {
        let list: Vec<String> = (i..i + k).map(|j| clock(times[j])).collect();
        let frames = if *k == 1 { format!("frame {}", i + 1) } else { format!("frames {}–{}", i + 1, i + k) };
        s.push_str(&format!("\nSheet {}, {}: {}", n + 1, frames, list.join(" · ")));
        i += k;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_json_reads_rotation_audio_and_rates() {
        let j = br#"{"streams":[{"codec_type":"video","codec_name":"h264","width":1920,"height":1080,"avg_frame_rate":"30000/1001","side_data_list":[{"rotation":-90}]},{"codec_type":"audio","codec_name":"aac"}],"format":{"duration":"12.400000"}}"#;
        let i = parse_probe(j).unwrap();
        assert_eq!((i.width, i.height), (Some(1080), Some(1920)), "a phone video on its side shows upright");
        assert_eq!(i.duration, Some(12.4));
        assert_eq!(summary(&i), "Duration 0:12.4 · 1080×1920 · h264 · 29.97 fps · audio aac");
        let none = br#"{"streams":[{"codec_type":"audio","codec_name":"aac"}],"format":{}}"#;
        assert!(parse_probe(none).is_none(), "no video stream");
        assert!(parse_probe(b"not json").is_none());
        let bare = parse_probe(br#"{"streams":[{"codec_type":"video","codec_name":"vp9<script>","avg_frame_rate":"0/0"}],"format":{"duration":"N/A"}}"#).unwrap();
        assert_eq!(summary(&bare), "Duration unknown · vp9script · no audio");
    }

    fn close(a: &[f64], b: &[f64]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    /// watch-videos A1: an 8 s clip gets a frame a second; 60 s gets 12 evenly spaced (plus cuts);
    /// from/to gets up to 6 full frames from that part.
    #[test]
    fn frame_times_for_8_s_60_s_and_a_part() {
        let p = plan(Some(8.0), None);
        assert!(close(&p.times(), &[0.5, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5]), "{:?}", p.times());
        assert_eq!((p.scene_gap, p.edge, p.keyframes, p.storyboard()), (None, STORY_EDGE, false, true));

        let p = plan(Some(60.0), None);
        let want: Vec<f64> = (0..12).map(|i| 2.5 + 5.0 * i as f64).collect();
        assert!(close(&p.times(), &want), "{:?}", p.times());
        assert_eq!((p.scene_gap, p.max, p.keyframes), (Some(2.5), 12, false));
        assert!(plan(Some(600.0), None).keyframes, "past 90 s only key frames are decoded");

        let part = resolve_span(Some(60.0), Span { from: Some(10.0), to: Some(13.0) }).unwrap();
        let p = plan(Some(60.0), part);
        assert!(close(&p.times(), &[10.5, 11.5, 12.5]), "{:?}", p.times());
        assert_eq!((p.edge, p.storyboard()), (FRAME_EDGE, false));
        let p = plan(Some(60.0), resolve_span(Some(60.0), Span { from: Some(30.0), to: None }).unwrap());
        assert_eq!(p.max, MAX_FRAMES, "a long part still gets 6");
        assert!(close(&p.times(), &[32.5, 37.5, 42.5, 47.5, 52.5, 57.5]), "{:?}", p.times());

        assert!(close(&plan(Some(0.4), None).times(), &[0.2]));
        assert_eq!(plan(Some(12.0), None).max, 12);
        assert_eq!(plan(None, None).max, MAX_STORY, "unknown length: a frame a second from the start");
        assert_eq!(clock(65.25), "1:05.2");
        assert_eq!(clock(3725.0), "1:02:05");
    }

    #[test]
    fn from_and_to_are_checked_against_the_video() {
        assert_eq!(resolve_span(Some(8.0), Span::default()), Ok(None));
        assert_eq!(resolve_span(Some(8.0), Span { from: Some(2.0), to: Some(99.0) }), Ok(Some((2.0, 8.0))), "to stops at the end");
        assert_eq!(resolve_span(None, Span { from: Some(2.0), to: None }), Ok(Some((2.0, 8.0))), "unknown length: 6 s");
        assert_eq!(resolve_span(Some(8.0), Span { from: None, to: Some(3.0) }), Ok(Some((0.0, 3.0))));
        assert_eq!(resolve_span(Some(8.0), Span { from: Some(9.0), to: None }).unwrap_err(), "The video is only 0:08.0 long, so there's nothing at 0:09.0. Give a from before the end.");
        assert_eq!(resolve_span(Some(8.0), Span { from: Some(5.0), to: Some(5.0) }).unwrap_err(), "to has to be after from.");
        for bad in [-1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                resolve_span(Some(8.0), Span { from: Some(bad), to: None }).unwrap_err(),
                "from and to are seconds from the start of the video, 0 or more, like from 12 and to 18."
            );
        }
    }

    /// The select expression counts even frames from `first`, so a cut in between doesn't shift
    /// the next one; cuts only on clips past 12 s.
    #[test]
    fn select_expression_matches_the_plan() {
        assert_eq!(
            select_expr(&plan(Some(8.0), None)),
            "if(isnan(prev_selected_t),gte(t,0.500),gt(floor((t-0.500)/1.000),floor((prev_selected_t-0.500)/1.000)))"
        );
        assert!(select_expr(&plan(Some(60.0), None)).ends_with("+gt(scene,0.3)*gte(t-prev_selected_t,2.500))"));
    }

    #[test]
    fn picks_keep_the_strongest_cuts_and_an_even_spread() {
        let few = [(0.5, 0.0), (1.5, 0.9)];
        assert_eq!(pick_frames(&few, 12), vec![0, 1]);
        // 20 frames, three cuts: all three kept, 9 more spread over the rest, in time order
        let mut many: Vec<(f64, f64)> = (0..20).map(|i| (i as f64, 0.0)).collect();
        for (i, s) in [(3, 0.5), (11, 0.8), (17, 0.31)] {
            many[i].1 = s;
        }
        let k = pick_frames(&many, 12);
        assert_eq!(k.len(), 12);
        assert!(k.windows(2).all(|w| w[0] < w[1]), "{k:?}");
        for cut in [3, 11, 17] {
            assert!(k.contains(&cut), "{k:?}");
        }
        // More cuts than half the board: the six strongest
        let cuts: Vec<(f64, f64)> = (0..20).map(|i| (i as f64, 0.31 + i as f64 / 100.0)).collect();
        let k = pick_frames(&cuts, 12);
        assert_eq!(k.len(), 12);
        assert!((14..20).all(|i| k.contains(&i)), "{k:?}");
    }

    #[test]
    fn sheets_hold_at_most_six_and_there_are_at_most_two() {
        assert_eq!(sheets(1), vec![1]);
        assert_eq!(sheets(6), vec![6]);
        assert_eq!(sheets(8), vec![4, 4]);
        assert_eq!(sheets(11), vec![6, 5]);
        assert_eq!(sheets(12), vec![6, 6]);
        assert_eq!(grid(1), (1, 1));
        assert_eq!(grid(4), (2, 2));
        assert_eq!(grid(5), (3, 2));
        assert_eq!(grid(6), (3, 2));
        let line = storyboard_line(&[0.5, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5]);
        assert_eq!(
            line,
            "\nStoryboard: 8 frames on 2 sheets. Read each sheet left to right, top to bottom.\n\
             Sheet 1, frames 1–4: 0:00.5 · 0:01.5 · 0:02.5 · 0:03.5\n\
             Sheet 2, frames 5–8: 0:04.5 · 0:05.5 · 0:06.5 · 0:07.5"
        );
        assert_eq!(storyboard_line(&[0.5]), "\nStoryboard: 1 frame on 1 sheet. Read each sheet left to right, top to bottom.\nSheet 1, frame 1: 0:00.5");
    }

    /// Rigel's note 1: the per-video cap is "more than 10 minutes", so a `>` turned `>=` (or a
    /// cap in the wrong unit) fails here.
    #[test]
    fn ten_minutes_of_sound_is_transcribed_and_a_second_more_is_too_long() {
        assert_eq!(MAX_AUDIO_SECS, 600.0);
        assert_eq!(over_audio_cap(600.0), None, "exactly 10 minutes is still sent");
        assert_eq!(over_audio_cap(599.5), None);
        assert_eq!(over_audio_cap(601.0), Some(Sound::TooLong(601.0)));
        assert_eq!(over_audio_cap(600.001), Some(Sound::TooLong(600.001)));
    }

    #[test]
    fn ffmpeg_metadata_is_read_back() {
        let picked = "frame:0    pts:30720   pts_time:2.5\nlavfi.scene_score=0.001543\nkwnt=1\nframe:1    pts:92160   pts_time:7.5\nlavfi.scene_score=0.62\nkwnt=1\nframe:2 pts:NOPTS pts_time:NOPTS\nkwnt=1\n";
        let p = parse_picked(picked);
        assert_eq!(p[..2], [(2.5, 0.001543), (7.5, 0.62)]);
        assert!(p[2].0.is_nan(), "a frame without a time gets the planned one");
        // ffmpeg 6.1 prints no silence_end at the end of the file: open silence runs to the end
        assert_eq!(silent_secs("frame:0 pts:0 pts_time:0\nlavfi.silence_start=0\n", 8.0), 8.0);
        assert_eq!(silent_secs("lavfi.silence_start=1\nlavfi.silence_end=2.5\nlavfi.silence_duration=1.5\nlavfi.silence_start=7\n", 8.0), 2.5);
        assert_eq!(silent_secs("", 8.0), 0.0);
    }

    #[test]
    fn tools_come_from_absolute_dirs_only() {
        let tmp = tempfile::tempdir().unwrap();
        let empty = tmp.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(find_tools(None, Some(empty.as_os_str()), &[]).is_none(), "PATH without ffmpeg");
        assert!(find_tools(None, None, &[]).is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let bin = tmp.path().join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            for n in ["ffprobe", "ffmpeg"] {
                std::fs::write(bin.join(n), "#!/bin/sh\n").unwrap();
                std::fs::set_permissions(bin.join(n), std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            let path = std::env::join_paths([empty.clone(), bin.clone()]).unwrap();
            assert_eq!(find_tools(None, Some(&path), &[]).unwrap().ffmpeg, bin.join("ffmpeg"));
            // Relative entries are skipped even when they hold the tools
            let rel = std::env::join_paths([PathBuf::from("."), PathBuf::from("bin")]).unwrap();
            assert!(find_tools(None, Some(&rel), &[]).is_none());
            std::fs::set_permissions(bin.join("ffmpeg"), std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(find_tools(None, Some(&path), &[]).is_none(), "not executable");
        }
    }

    /// The Mac app's own ffmpeg (watch-videos part B) wins over PATH and Homebrew, but only as a
    /// pair: with one of the two missing from the app, both come from PATH.
    #[cfg(unix)]
    #[test]
    fn the_apps_own_ffmpeg_comes_before_path_and_homebrew() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let tool = |dir: &Path, name: &str| {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(name), "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let app = tmp.path().join("kwant.app/Contents/MacOS");
        let path_bin = tmp.path().join("usr/bin");
        let homebrew = tmp.path().join("opt/homebrew/bin");
        for dir in [&app, &path_bin, &homebrew] {
            tool(dir, "ffprobe");
            tool(dir, "ffmpeg");
        }
        let bundled = app_bundle_dir(&app.join("kwant")).unwrap();
        assert_eq!(bundled, app);
        let found = find_tools(Some(&bundled), Some(path_bin.as_os_str()), &[&homebrew]).unwrap();
        assert_eq!((found.ffprobe, found.ffmpeg), (app.join("ffprobe"), app.join("ffmpeg")));

        std::fs::remove_file(app.join("ffmpeg")).unwrap();
        let found = find_tools(Some(&bundled), Some(path_bin.as_os_str()), &[&homebrew]).unwrap();
        assert_eq!((found.ffprobe, found.ffmpeg), (path_bin.join("ffprobe"), path_bin.join("ffmpeg")), "never half the app's pair");
        let found = find_tools(Some(&bundled), None, &[&homebrew]).unwrap();
        assert_eq!(found.ffmpeg, homebrew.join("ffmpeg"));

        // A relative folder is never trusted as the app's
        tool(&app, "ffmpeg");
        assert!(find_tools(Some(Path::new("kwant.app/Contents/MacOS")), None, &[]).is_none());
    }

    // Unix paths: on Windows "/Applications/…" has no drive letter, so it isn't absolute and is
    // rightly not a bundle; the Windows-shaped case is below.
    #[cfg(unix)]
    #[test]
    fn only_a_mac_apps_own_folder_counts_as_bundled() {
        let macos = Path::new("/Applications/kwant.app/Contents/MacOS");
        assert_eq!(app_bundle_dir(&macos.join("kwant")).as_deref(), Some(macos));
        let dmg = Path::new("/Volumes/kwant/kwant.APP/Contents/MacOS/kwant");
        assert_eq!(app_bundle_dir(dmg).as_deref(), Some(Path::new("/Volumes/kwant/kwant.APP/Contents/MacOS")));
        for exe in [
            "/usr/local/bin/kwnt",
            "/usr/bin/kwant",
            "/tmp/.mount_kwantXYZ/usr/bin/kwant",
            "/Users/me/Contents/MacOS/kwant",
            "/Users/me/kwant.app/MacOS/kwant",
            "kwant.app/Contents/MacOS/kwant",
            "kwnt",
        ] {
            assert_eq!(app_bundle_dir(Path::new(exe)), None, "{exe}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_path_shaped_like_an_app_folder_counts_only_when_absolute() {
        let macos = Path::new(r"C:\Applications\kwant.app\Contents\MacOS");
        assert_eq!(app_bundle_dir(&macos.join("kwant.exe")).as_deref(), Some(macos));
        for exe in [r"\Applications\kwant.app\Contents\MacOS\kwant", r"kwant.app\Contents\MacOS\kwant", r"C:\Program Files\kwant\kwnt.exe"] {
            assert_eq!(app_bundle_dir(Path::new(exe)), None, "{exe}");
        }
    }

    #[tokio::test]
    async fn without_ffmpeg_the_bot_gets_the_size_and_one_line() {
        let tmp = tempfile::tempdir().unwrap();
        let w = describe_with(None, "clip.mp4", "video/mp4", 8 * 1024 * 1024, &tmp.path().join("x"), tmp.path(), Duration::from_secs(5), Span::default())
            .await;
        assert!(!w.is_error);
        assert_eq!(w.blocks[0]["text"], format!("clip.mp4 is a video (video/mp4, 8.0 MB). {NO_FFMPEG}"));
        assert_eq!(w.blocks.len(), 1);
        assert_eq!(w.sound, Sound::NotRead);
    }

    /// A binary that can't be started (gone since the lookup, not executable, missing libraries)
    /// is the server's problem: the bot isn't told the file is damaged.
    #[tokio::test]
    async fn an_ffmpeg_that_cannot_start_is_not_blamed_on_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let blob = tmp.path().join("blob");
        std::fs::write(&blob, b"\0\0\0\x20ftypisom").unwrap();
        let not_exec = tmp.path().join("ffprobe");
        std::fs::write(&not_exec, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&not_exec, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        for ffprobe in [tmp.path().join("missing/ffprobe"), not_exec] {
            let tools = Tools { ffprobe: ffprobe.clone(), ffmpeg: tmp.path().join("missing/ffmpeg") };
            let w = describe_with(Some(tools), "clip.mp4", "video/mp4", 2048, &blob, tmp.path(), Duration::from_secs(5), Span::default()).await;
            assert!(w.is_error, "{ffprobe:?}");
            assert_eq!(w.blocks[0]["text"], "Couldn't look inside clip.mp4 (video/mp4, 2 KB): ffmpeg couldn't start on this server.");
        }
        let left: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("video-")).collect();
        assert!(left.is_empty(), "temp dirs removed");
    }

    /// A hostile file that makes ffprobe (or ffmpeg) hang: the read stops at its deadline, the
    /// whole process group is killed and the temp dir is gone.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_hanging_ffmpeg_is_stopped_at_the_deadline_and_killed() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let pidfile = tmp.path().join("pid");
        // The fake tool forks a child that sleeps, so the kill has to reach the whole group
        let script = format!("#!/bin/sh\nsleep 60 &\necho $! > {}\nwait\n", pidfile.display());
        for n in ["ffprobe", "ffmpeg"] {
            std::fs::write(bin.join(n), &script).unwrap();
            std::fs::set_permissions(bin.join(n), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let tools = Tools { ffprobe: bin.join("ffprobe"), ffmpeg: bin.join("ffmpeg") };
        let blob = tmp.path().join("blob");
        std::fs::write(&blob, b"\0\0\0\x20ftypisom").unwrap();
        let work = tmp.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        let start = Instant::now();
        let w = describe_with(Some(tools), "evil.mp4", "video/mp4", 16, &blob, &work, Duration::from_secs(1), Span::default()).await;
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
        assert!(w.is_error);
        assert!(w.blocks[0]["text"].as_str().unwrap().contains("took longer than 1 seconds"), "{:?}", w.blocks);
        assert_eq!(std::fs::read_dir(&work).unwrap().count(), 0, "temp dir removed");
        let pid: i32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
        // SIGKILL to the group is asynchronous; give the kernel a moment
        let mut gone = false;
        for _ in 0..50 {
            // SAFETY: kill(2) with signal 0 only checks the pid
            if unsafe { libc::kill(pid, 0) } != 0 {
                gone = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(gone, "the sleeping grandchild was killed with the group");
    }
}
