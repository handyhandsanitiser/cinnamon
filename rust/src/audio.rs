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
pub fn preset<'a>(steps: &[&'a str]) -> Result<(&'a str, usize)> {
    let (format, n) = match steps {
        [effects @ .., "convert", fmt] if FORMATS.contains(fmt) => (*fmt, effects.len()),
        _ => ("mp3", steps.len()),
    };
    ensure!(
        !steps.is_empty() && n <= 10 && steps[..n].iter().all(|s| EFFECTS.contains(s)),
        "Invalid preset"
    );
    Ok((format, n))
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
    let pcm = dir.join("stereo.f32");
    let mut decode = Command::new("ffmpeg");
    decode.args(["-nostdin", "-v", "error"]);
    input(&mut decode, src)?;
    run(decode
        .args([
            "-map",
            "0:a:0",
            "-af",
            &filters.join(","),
            "-ac",
            "2",
            "-ar",
            "44100",
            "-fs",
            &(MAX + 1).to_string(),
            "-f",
            "f32le",
        ])
        .arg(&pcm))
    .await?;
    ensure!(pcm.metadata()?.len() <= MAX, "Track too long for loudv2");
    let samples = tokio::fs::read(&pcm).await?;
    let processed = tokio::task::spawn_blocking(move || crate::dsp::process(samples)).await??;
    tokio::fs::write(&pcm, processed).await?;
    let raw = [
        "-nostdin",
        "-hide_banner",
        "-f",
        "f32le",
        "-ar",
        "44100",
        "-ac",
        "2",
        "-i",
    ];
    let report = run(Command::new("ffmpeg").args(raw).arg(&pcm).args([
        "-af",
        "ebur128=framelog=verbose",
        "-f",
        "null",
        "-",
    ]))
    .await?;
    let integrated: f64 = report
        .rsplit_once("I:")
        .and_then(|(_, v)| v.split_whitespace().next())
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| anyhow::anyhow!("Missing loudness measurement"))?;
    // Upstream deliberately uses positive 12 LUFS before hard clipping.
    let gain = if integrated > -70.0 {
        12.0 - integrated
    } else {
        0.0
    };
    let output = dir.join("processed.wav");
    run(Command::new("ffmpeg")
        .args(raw)
        .arg(&pcm)
        .args([
            "-af",
            &format!("volume={gain}dB,asoftclip=type=hard"),
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&output))
    .await?;
    Ok(output)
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
                let mut decode = Command::new("ffmpeg");
                decode.args(["-nostdin", "-v", "error"]);
                input(&mut decode, &src)?;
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
                    .arg(&path))
                .await?;
                ensure!(path.metadata()?.len() <= LIMIT, "Track exceeds PCM limit");
                let wav = tokio::fs::read(&path).await?;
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
        let map = (0..n)
            .map(|i| format!("c{i}=c0"))
            .collect::<Vec<_>>()
            .join("|");
        filters.push(format!("aformat=channel_layouts=mono,pan={n}C|{map}"));
    }
    let mut c = Command::new("ffmpeg");
    c.args(["-nostdin", "-v", "error", "-n"]);
    input(&mut c, &src)?;
    if let Some(p) = intro {
        input(&mut c, p)?;
        let fmt = "aresample=44100,aformat=channel_layouts=stereo,asetpts=PTS-STARTPTS";
        c.args([
            "-filter_complex",
            &format!("[1:a:0]{fmt}[a];[0:a:0]{fmt}[b];[a][b]concat=n=2:v=0:a=1"),
            "-vn",
        ]);
    } else {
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
