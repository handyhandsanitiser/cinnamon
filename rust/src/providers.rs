use anyhow::{Result, bail, ensure};
use std::{path::Path, time::Instant};
use tokio::process::Command;
use url::Url;

const HOSTS: [&str; 3] = ["litterbox.catbox.moe", "tmpfiles.org", "tempfile.org"];

async fn ping(host: &str) -> Option<u128> {
    let start = Instant::now();
    let result = Command::new("curl")
        .kill_on_drop(true)
        .args([
            "-q",
            "-sS",
            "-I",
            "--max-time",
            "3",
            &format!("https://{host}/"),
        ])
        .output()
        .await
        .ok()?;
    result.status.success().then(|| start.elapsed().as_millis())
}
async fn probes() -> Vec<(&'static str, Option<u128>)> {
    let (a, b, c) = tokio::join!(ping(HOSTS[0]), ping(HOSTS[1]), ping(HOSTS[2]));
    HOSTS.into_iter().zip([a, b, c]).collect()
}
pub async fn status() -> String {
    probes()
        .await
        .into_iter()
        .map(|(host, t)| {
            format!(
                "{host} — {}",
                t.map(|n| format!("{n} ms"))
                    .unwrap_or_else(|| "unreachable".into())
            )
        })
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
    ensure!(
        url.host_str() == Some(host)
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none()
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
    hosts.sort_by_key(|(_, ms)| ms.unwrap_or(u128::MAX));
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("mp3");
    for (host, _) in hosts {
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
        if out.status.success()
            && let Ok(url) = link(host, &String::from_utf8_lossy(&out.stdout))
        {
            return Ok(url);
        }
    }
    bail!("Upload failed")
}

#[test]
fn provider_links() {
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
