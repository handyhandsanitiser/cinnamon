use anyhow::{Result, bail, ensure};
use std::path::{Path, PathBuf};
use tokio::process::Command;
use url::Url;

pub const LIMIT: u64 = 10 * 1024 * 1024;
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

pub async fn render(
    src: &Path,
    intro: Option<&Path>,
    effects: &[&str],
    channels: Option<u8>,
    out: &Path,
) -> Result<()> {
    let ext = out.extension().and_then(|s| s.to_str()).unwrap_or("");
    ensure!(matches!(
        ext,
        "wav" | "mp3" | "ogg" | "m4a" | "flac" | "opus" | "aac"
    ));
    ensure!(effects.len() <= 10);
    let mut filters = vec!["aresample=44100".to_string()];
    for effect in effects {
        let filter = match *effect {
            "compress" => continue,
            "nobass" => "highpass=f=300:p=1,volume=4dB",
            "loud" => "aformat=channel_layouts=stereo,volume=300dB,asoftclip=type=hard",
            "loudv2" => {
                "highpass=f=85,acompressor=threshold=0.11:ratio=4.5,asoftclip=type=tanh,loudnorm=I=-12:TP=-1.5:LRA=7,aresample=44100"
            }
            "normalize" => "loudnorm=I=-16:TP=-1.5:LRA=11,aresample=44100",
            "2db" => {
                filters.push("highpass=f=10:p=1".into());
                let mut probe = Command::new("ffmpeg");
                probe.args(["-nostdin", "-hide_banner"]);
                input(&mut probe, src)?;
                let log = run(probe.args([
                    "-vn",
                    "-af",
                    &format!("{},volumedetect", filters.join(",")),
                    "-f",
                    "null",
                    "-",
                ]))
                .await?;
                let peak: f32 = log
                    .split("max_volume: ")
                    .nth(1)
                    .and_then(|s| s.split_whitespace().next())
                    .ok_or_else(|| anyhow::anyhow!("missing peak"))?
                    .parse()?;
                let target = if matches!(ext, "mp3" | "ogg") {
                    -2.5
                } else {
                    -2.0
                };
                filters.push(format!("volume={}dB", target - peak));
                continue;
            }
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
    input(&mut c, src)?;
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
    Ok(())
}
