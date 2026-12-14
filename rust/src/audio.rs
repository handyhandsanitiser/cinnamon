use anyhow::{Result, bail, ensure};
use std::path::{Path, PathBuf};
use tokio::process::Command;
use url::Url;

pub const LIMIT: u64 = 10 * 1024 * 1024;
pub const FORMATS: &[&str] = &["wav", "mp3", "ogg", "m4a", "flac", "opus", "aac", "wma"];
pub fn format_name(value: &str) -> Option<&'static str> {
    FORMATS
        .iter()
        .copied()
        .find(|s| s.eq_ignore_ascii_case(value.trim().trim_start_matches('.')))
}
pub fn source_format(url: &str) -> &'static str {
    Url::parse(url)
        .ok()
        .and_then(|u| {
            u.path()
                .rsplit_once('.')
                .and_then(|(_, ext)| format_name(ext))
        })
        .unwrap_or("mp3")
}
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    format: &'static str,
    effect: Option<&'static str>,
    channels: Option<u8>,
}

pub fn preset(tokens: &[&str], source: &str) -> Result<Vec<Step>> {
    let mut format = format_name(source).unwrap_or("mp3");
    let mut tokens = tokens.iter().flat_map(|s| s.split_whitespace()).peekable();
    let mut stages = Vec::new();
    while let Some(token) = tokens.next() {
        let mut step = Step {
            format,
            effect: None,
            channels: None,
        };
        if token.eq_ignore_ascii_case("convert") {
            if let Some(next) = tokens.peek().and_then(|s| format_name(s)) {
                format = next;
                tokens.next();
            }
        } else if let Some(named) = format_name(token) {
            format = named;
            if tokens.peek().is_some() {
                continue;
            }
        } else if token.eq_ignore_ascii_case("createchannels") {
            let n = tokens
                .next()
                .ok_or_else(|| anyhow::anyhow!("Channel count required"))?
                .parse::<u8>()?;
            ensure!((1..=32).contains(&n));
            step.channels = Some(n);
            format = "ogg";
        } else {
            let effect = EFFECTS
                .iter()
                .copied()
                .find(|s| s.eq_ignore_ascii_case(token))
                .ok_or_else(|| anyhow::anyhow!("Unknown preset effect"))?;
            if effect == "compress" && !matches!(format, "ogg" | "m4a") {
                format = "mp3";
            }
            step.effect = Some(effect);
        }
        step.format = format;
        stages.push(step);
        ensure!(stages.len() <= 10, "Too many preset steps");
    }
    ensure!(!stages.is_empty(), "Empty preset");
    Ok(stages)
}

pub async fn run_preset(dir: &Path, src: &Path, stages: &[Step]) -> Result<PathBuf> {
    ensure!(!stages.is_empty());
    let mut input_path = src.to_path_buf();
    for (i, step) in stages.iter().enumerate() {
        let name = if i + 1 == stages.len() {
            "cinnamon".into()
        } else {
            format!("step-{i}")
        };
        let output = dir.join(format!("{name}.{}", step.format));
        render(
            &input_path,
            None,
            step.effect.as_slice(),
            step.channels,
            &output,
        )
        .await?;
        input_path = output;
    }
    Ok(input_path)
}

#[test]
fn preset_order_and_formats() {
    let plan = preset(
        &[
            "WAV",
            "NoBass",
            "compress",
            "convert",
            "FLAC",
            "createchannels 4",
        ],
        "ogg",
    )
    .unwrap();
    assert_eq!(
        plan.iter().map(|s| s.format).collect::<Vec<_>>(),
        ["wav", "mp3", "flac", "ogg"]
    );
    assert_eq!(plan[3].channels, Some(4));
    assert_eq!(preset(&["2db"], "m4a").unwrap()[0].format, "m4a");
    for token in [
        "createchannels 0",
        "createchannels 33",
        "createchannels",
        "invalid",
        "",
    ] {
        assert!(preset(&[token], "wav").is_err());
    }
}
pub const EFFECTS: &[&str] = &["nobass", "loud", "loudv2", "2db", "normalize", "compress"];

async fn run(c: &mut Command) -> Result<String> {
    let out = c.kill_on_drop(true).output().await?;
    let log = String::from_utf8_lossy(&out.stderr);
    ensure!(
        out.status.success(),
        "{}",
        log.chars().take(600).collect::<String>()
    );
    Ok(log.into_owned())
}

pub async fn fetch(dir: &Path, i: usize, raw: &str, music: bool) -> Result<PathBuf> {
    let url = Url::parse(raw)?;
    ensure!(
        url.scheme() == "https"
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
    );
    let host = url.host_str().unwrap_or("");
    let path = dir.join(format!("source{i}"));
    if music {
        ensure!(matches!(
            host,
            "youtube.com"
                | "www.youtube.com"
                | "music.youtube.com"
                | "m.youtube.com"
                | "youtu.be"
                | "soundcloud.com"
                | "www.soundcloud.com"
                | "on.soundcloud.com"
        ));
        run(Command::new("yt-dlp")
            .current_dir(dir)
            .args([
                "--ignore-config",
                "--no-playlist",
                "--max-filesize",
                "64M",
                "-f",
                "bestaudio/best",
                "-o",
            ])
            .arg(&path)
            .arg("--")
            .arg(url.as_str()))
        .await?;
    } else {
        ensure!(
            matches!(host, "cdn.discordapp.com" | "media.discordapp.net")
                && url.path().starts_with("/attachments/")
        );
        run(Command::new("curl")
            .args(["-q", "-fsS", "--max-filesize", "67108864", "-o"])
            .arg(&path)
            .arg("--")
            .arg(url.as_str()))
        .await?;
    }
    ensure!(path.metadata()?.len() <= 67108864);
    Ok(path)
}

fn input(c: &mut Command, p: &Path) -> Result<()> {
    c.args([
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        "mp3,ogg,wav,flac,mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,aac,aiff,asf",
        "-i",
    ])
    .arg(p.canonicalize()?);
    Ok(())
}

async fn loud_v2(src: &Path, filters: &[String], dir: &Path) -> Result<PathBuf> {
    const MAX: u64 = 128 * 1024 * 1024;
    let pcm = dir.join("decoded.wav");
    let mut decode = Command::new("ffmpeg");
    decode.args(["-nostdin", "-v", "error"]);
    input(&mut decode, src)?;
    run(decode
        .args([
            "-map",
            "0:a:0",
            "-af",
            &filters.join(","),
            "-c:a",
            "pcm_f64le",
            "-fs",
            &(MAX + 1).to_string(),
        ])
        .arg(&pcm))
    .await?;
    ensure!(pcm.metadata()?.len() <= MAX, "Track too long for loudv2");
    let wav = tokio::fs::read(&pcm).await?;
    let (bytes, rate, channels) =
        tokio::task::spawn_blocking(move || crate::dsp::process(wav)).await??;
    let raw = dir.join("processed.pcm");
    tokio::fs::write(&raw, bytes).await?;
    let output = dir.join("processed.wav");
    run(Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "s16le",
            "-ar",
            &rate.to_string(),
            "-ac",
            &channels.to_string(),
            "-i",
        ])
        .arg(raw)
        .arg(&output))
    .await?;
    Ok(output)
}

async fn decode_pcm(src: &Path, filters: &[String], path: &Path) -> Result<Vec<u8>> {
    let mut decode = Command::new("ffmpeg");
    decode.args(["-nostdin", "-v", "error"]);
    input(&mut decode, src)?;
    const LIMIT: u64 = 128 * 1024 * 1024;
    run(decode
        .args([
            "-map",
            "0:a:0",
            "-af",
            &filters.join(","),
            "-c:a",
            "pcm_s16le",
            "-fs",
            &(LIMIT + 1).to_string(),
        ])
        .arg(path))
    .await?;
    ensure!(path.metadata()?.len() <= LIMIT, "Track exceeds PCM limit");
    Ok(tokio::fs::read(path).await?)
}

pub async fn render(
    src: &Path,
    intro: Option<&Path>,
    effects: &[&str],
    channels: Option<u8>,
    out: &Path,
) -> Result<()> {
    let ext = out.extension().and_then(|s| s.to_str()).unwrap_or("");
    ensure!(FORMATS.contains(&ext));
    ensure!(effects.len() <= 10);
    let mut stage = None;
    let mut src = src.to_path_buf();
    let mut filters = vec!["anull".to_string()];
    for effect in effects {
        let filter = match *effect {
            "compress" => continue,
            "nobass" | "2db" => {
                let dir = tempfile::tempdir()?;
                let path = dir.path().join("filtered.wav");
                let wav = decode_pcm(&src, &filters, &path).await?;
                let normalize = *effect == "2db";
                let lossy = matches!(ext, "mp3" | "ogg");
                let wav = tokio::task::spawn_blocking(move || {
                    crate::dsp::high_pass(wav, normalize, lossy)
                })
                .await??;
                tokio::fs::write(&path, wav).await?;
                src = path;
                stage = Some(dir);
                filters.truncate(1);
                continue;
            }
            "loud" => "aformat=channel_layouts=stereo,volume=300dB,asoftclip=type=hard",
            "loudv2" => {
                let dir = tempfile::tempdir()?;
                src = loud_v2(&src, &filters, dir.path()).await?;
                stage = Some(dir);
                filters.truncate(1);
                continue;
            }
            "normalize" => "loudnorm=I=-16:TP=-1.5:LRA=11,aresample=44100",
            _ => bail!("unknown effect"),
        };
        filters.push(filter.into());
    }
    if let Some(n) = channels {
        ensure!((1..=32).contains(&n) && matches!(ext, "ogg" | "wav"));
    }
    let mut c = Command::new("ffmpeg");
    c.args(["-nostdin", "-v", "error", "-n"]);
    let raw_dir;
    if channels.is_some() || intro.is_some() || effects.contains(&"compress") {
        raw_dir = tempfile::tempdir()?;
        let tmp = raw_dir.path();
        let main = decode_pcm(&src, &filters, &tmp.join("main.wav")).await?;
        let prefix = if let Some(p) = intro {
            Some(decode_pcm(p, &["anull".into()], &tmp.join("intro.wav")).await?)
        } else {
            None
        };
        let (pcm, rate, ch) = tokio::task::spawn_blocking(move || {
            if channels.is_some() {
                crate::dsp::downmix(main)
            } else {
                crate::dsp::sync_pcm(main, prefix)
            }
        })
        .await??;
        let raw = tmp.join("joined.pcm");
        tokio::fs::write(&raw, pcm).await?;
        c.args([
            "-f",
            "s16le",
            "-ar",
            &rate.to_string(),
            "-ac",
            &ch.to_string(),
            "-i",
        ])
        .arg(raw);
        if let Some(n) = channels {
            let map = (0..n)
                .map(|i| format!("c{i}=c0"))
                .collect::<Vec<_>>()
                .join("|");
            c.args(["-af", &format!("pan={n}C|{map}")]);
        }
        if ch > 2 && ext == "mp3" {
            c.args(["-ac", "2"]);
        }
    } else {
        input(&mut c, &src)?;
        c.args(["-map", "0:a:0", "-af", &filters.join(",")]);
    }
    if ext == "ogg" {
        c.args(["-c:a", "libvorbis"]);
    }
    if effects.contains(&"compress") {
        c.args(["-b:a", "96k", "-ar", "44100"]);
    }
    run(c.args(["-map_metadata", "-1"]).arg(out)).await?;
    drop(stage);
    Ok(())
}

#[test]
fn supported_names() {
    assert_eq!(format_name(".WAV"), Some("wav"));
    assert_eq!(format_name("WMA"), Some("wma"));
    assert_eq!(
        source_format("https://example.org/song.FLAC?x=.wav"),
        "flac"
    );
    assert_eq!(source_format("https://example.org/no-format"), "mp3");
    assert_eq!(format_name("../wav"), None);
}
#[tokio::test]
async fn render_preset_in_order() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let src = tmp.path().join("track.wav");
    run(Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=sample_rate=48000:duration=0.25",
        ])
        .arg(&src))
    .await?;
    let stages = preset(&["nobass", "compress", "convert", "flac"], "wav")?;
    let output = run_preset(tmp.path(), &src, &stages).await?;
    assert!(tmp.path().join("step-0.wav").is_file());
    assert!(tmp.path().join("step-1.mp3").is_file());
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_name,sample_rate",
        ])
        .arg(output)
        .output()
        .await?;
    let text = String::from_utf8(probe.stdout)?;
    assert!(text.contains("codec_name=flac") && text.contains("sample_rate=44100"));
    Ok(())
}
