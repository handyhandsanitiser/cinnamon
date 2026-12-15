use anyhow::{Result, bail, ensure};
use std::{path::Path, time::Instant};
use tokio::process::Command;
use url::Url;

const HOSTS: [&str; 3] = ["litterbox.catbox.moe", "tmpfiles.org", "tempfile.org"];

#[derive(Debug)]
struct Probe {
    ms: u128,
    result: Result<u16, String>,
}
impl Probe {
    fn healthy(&self) -> bool {
        matches!(self.result, Ok(200..=299))
    }
    fn describe(&self) -> String {
        match &self.result {
            Ok(code) => format!("HTTP {code} in {} ms", self.ms),
            Err(err) => err.clone(),
        }
    }
}
fn failure(code: Option<i32>) -> String {
    match code {
        Some(6) => "DNS lookup failed".into(),
        Some(7) => "Connection failed".into(),
        Some(28) => "Timed out".into(),
        Some(35 | 60) => "TLS connection failed".into(),
        _ => format!("curl failed ({})", code.unwrap_or(-1)),
    }
}
async fn ping(host: &str) -> Probe {
    let start = Instant::now();
    let dest = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let out = Command::new("curl")
        .kill_on_drop(true)
        .args([
            "-q",
            "-sS",
            "--max-time",
            "6",
            "--max-filesize",
            "1048576",
            "-o",
            dest,
            "-w",
            "%{http_code}",
            &format!("https://{host}/"),
        ])
        .output()
        .await;
    let result = match out {
        Err(_) => Err("Cannot start curl".into()),
        Ok(r) if !r.status.success() => Err(failure(r.status.code())),
        Ok(r) => String::from_utf8_lossy(&r.stdout)
            .trim()
            .parse()
            .map_err(|_| "Invalid HTTP status".to_string()),
    };
    Probe {
        ms: start.elapsed().as_millis(),
        result,
    }
}
async fn probes() -> Vec<(&'static str, Probe)> {
    let (a, b, c) = tokio::join!(ping(HOSTS[0]), ping(HOSTS[1]), ping(HOSTS[2]));
    HOSTS.into_iter().zip([a, b, c]).collect()
}
pub async fn status() -> String {
    probes()
        .await
        .into_iter()
        .map(|(host, p)| format!("{host} — {}", p.describe()))
        .collect::<Vec<_>>()
        .join("\n")
}
fn link(host: &str, body: &str) -> Result<Url> {
    let mut url = if host == HOSTS[0] {
        Url::parse(body.trim())?
    } else {
        let value: serde_json::Value = serde_json::from_str(body)?;
        let Some(link) = ["/data/url", "/file/url", "/url", "/link"]
            .into_iter()
            .find_map(|key| value.pointer(key)?.as_str())
        else {
            bail!("No file URL")
        };
        Url::parse(link)?
    };
    // Litterbox serves generated links from a separate download hostname.
    let valid_host = url.host_str() == Some(host)
        || (host == HOSTS[0] && url.host_str() == Some("litter.catbox.moe"));
    ensure!(
        valid_host && url.username().is_empty() && url.password().is_none() && url.port().is_none()
    );
    if host == HOSTS[1] {
        url.set_scheme("https")
            .map_err(|_| anyhow::anyhow!("Invalid scheme"))?;
        if !url.path().starts_with("/dl/") {
            url.set_path(&format!("/dl{}", url.path()));
        }
    }
    ensure!(url.scheme() == "https" && url.path().len() > 1 && url.as_str().len() < 1500);
    Ok(url)
}
pub async fn upload(path: &Path) -> Result<Url> {
    let mut hosts = probes().await;
    hosts.sort_by_key(|(_, p)| (!p.healthy(), p.ms));
    for (host, _) in hosts {
        if let Ok(url) = upload_one(host, path).await {
            return Ok(url);
        }
    }
    bail!("Upload failed")
}
async fn upload_one(host: &str, path: &Path) -> Result<Url> {
    ensure!(HOSTS.contains(&host));
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("mp3");
    let mut cmd = Command::new("curl");
    cmd.kill_on_drop(true)
        .current_dir(path.parent().unwrap())
        .args(["-q", "-fsS", "--max-time", "35", "--max-filesize", "65536"]);
    let (field, endpoint) = match host {
        "litterbox.catbox.moe" => {
            cmd.args(["-F", "reqtype=fileupload", "-F", "time=1h"]);
            ("fileToUpload", "resources/internals/api.php")
        }
        "tmpfiles.org" => ("file", "api/v1/upload"),
        _ => ("file", "api"),
    };
    let part = format!(
        "{field}=@cinnamon.{ext};filename={}.{ext}",
        uuid::Uuid::new_v4().simple()
    );
    let out = cmd
        .args(["-F", &part, &format!("https://{host}/{endpoint}")])
        .output()
        .await?;
    if !out.status.success() {
        bail!("{}", failure(out.status.code()))
    }
    link(host, &String::from_utf8_lossy(&out.stdout))
        .map_err(|_| anyhow::anyhow!("Provider returned no usable file URL"))
}

#[tokio::test]
#[ignore = "requires explicit live test opt-in"]
async fn live_synthetic_roundtrip() -> Result<()> {
    if std::env::var("CINNAMON_LIVE_TONE").as_deref() != Ok("yes") {
        println!("No public upload requested");
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("cinnamon.mp3");
    let created = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.35",
            "-map_metadata",
            "-1",
            "-fflags",
            "+bitexact",
            "-c:a",
            "libmp3lame",
        ])
        .arg(&file)
        .status()
        .await?;
    ensure!(created.success());
    let expected = tokio::fs::read(&file).await?;
    ensure!(!expected.is_empty() && expected.len() < 65536);
    let mut passed = 0;
    for host in HOSTS {
        let url = match upload_one(host, &file).await {
            Ok(url) => url,
            Err(err) => {
                println!("{host} upload failed: {err}");
                continue;
            }
        };
        let result = Command::new("curl")
            .args([
                "-q",
                "-fsS",
                "--max-time",
                "20",
                "--max-filesize",
                "65536",
                "--",
            ])
            .arg(url.as_str())
            .output()
            .await?;
        if result.status.success() && result.stdout == expected {
            passed += 1;
            println!("{host} exact byte match")
        } else {
            println!("{host} download did not match")
        }
    }
    ensure!(
        passed == HOSTS.len(),
        "{passed} of 3 provider round trips verified"
    );
    Ok(())
}

#[test]
fn provider_links() {
    assert!(link(HOSTS[0], "https://litter.catbox.moe/test.mp3\n").is_ok());
    assert!(link(HOSTS[0], "https://litter.catbox.moe.invalid/test.mp3").is_err());
    assert!(link(HOSTS[0], "http://litter.catbox.moe/test.mp3").is_err());
    assert_eq!(
        link(
            HOSTS[1],
            r#"{"data":{"url":"http://tmpfiles.org/123/audio.mp3"}}"#
        )
        .unwrap()
        .as_str(),
        "https://tmpfiles.org/dl/123/audio.mp3"
    );
    assert!(link(HOSTS[0], "https://other.invalid/file").is_err());
    assert!(link(HOSTS[2], r#"{"file":{"url":"https://tempfile.org/audio"}}"#).is_ok());
}
