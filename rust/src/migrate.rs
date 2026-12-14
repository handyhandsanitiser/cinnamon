use crate::{
    audio,
    state::{Application, Data},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, de::DeserializeOwned};
use std::{collections::BTreeMap, fs::File, path::Path};

#[derive(Deserialize)]
struct Key {
    #[serde(flatten)]
    info: crate::state::KeyInfo,
    used: bool,
    user_id: Option<u64>,
}
#[derive(Deserialize)]
struct Preset {
    owner: u64,
    steps: Vec<String>,
}
#[derive(Deserialize)]
struct App {
    #[serde(flatten)]
    review: crate::state::Review,
    id: usize,
    user_id: u64,
    reason: String,
    heard_from: String,
    invited_by: String,
    what_is: String,
    status: String,
}
#[derive(Deserialize)]
struct Stats {
    #[serde(default)]
    errors: BTreeMap<String, u64>,
    commands: BTreeMap<String, u64>,
    users: BTreeMap<u64, User>,
}
#[derive(Deserialize)]
struct User {
    #[serde(flatten)]
    profile: crate::state::Profile,
    commands: u64,
}

fn read<T: DeserializeOwned>(dir: &Path, name: &str) -> Result<T> {
    let input = std::fs::read(dir.join(name)).with_context(|| format!("Cannot read {name}"))?;
    serde_json::from_slice(&input)
        .map_err(|err| anyhow::anyhow!("Invalid {name} at line {}", err.line()))
}

pub fn import(dir: &Path, dest: &Path) -> Result<()> {
    ensure!(!dest.try_exists()?, "State file already exists");
    let mut data = Data::default();
    let keys: BTreeMap<String, Key> = read(dir, "keys.json")?;
    for (key, v) in keys {
        ensure!(
            !key.is_empty() && v.used == v.user_id.is_some() && v.user_id != Some(0),
            "Inconsistent key record"
        );
        data.key_info.insert(key.clone(), v.info);
        data.keys.insert(key, v.user_id);
    }
    let mut apps: Vec<App> = read(dir, "applications.json")?;
    apps.sort_by_key(|a| a.id);
    for a in apps {
        ensure!(
            a.id == data.apps.len() + 1 && a.user_id != 0,
            "Invalid application numbering or user"
        );
        let status = match a.status.as_str() {
            "accepted" => "accept",
            "rejected" => "reject",
            "pending" => "pending",
            _ => anyhow::bail!("Invalid application status"),
        };
        data.apps.push(Application {
            user: a.user_id,
            review: a.review,
            answers: vec![a.reason, a.heard_from, a.invited_by, a.what_is],
            decision: status.into(),
        });
    }
    let mut skipped = 0;
    let presets: BTreeMap<String, Preset> = read(dir, "presets.json")?;
    for (name, p) in presets {
        let steps: Vec<_> = p.steps.iter().map(String::as_str).collect();
        if audio::preset(&steps, "mp3").is_err() {
            skipped += 1;
            continue;
        }
        data.presets
            .entry(p.owner)
            .or_default()
            .insert(name, p.steps);
    }
    let stats: Stats = read(dir, "stats.json")?;
    data.errors = stats.errors;
    data.counts = stats.commands;
    data.profiles = stats
        .users
        .iter()
        .map(|(id, u)| (*id, u.profile.clone()))
        .collect();
    data.users = stats
        .users
        .into_iter()
        .map(|(id, u)| (id, u.commands))
        .collect();
    let history: Vec<(String, String, u8)> = read(dir, "history.json")?;
    for (command, stamp, _) in history {
        let fmt = time::format_description::well_known::Iso8601::DEFAULT;
        let at = time::OffsetDateTime::parse(&stamp, &fmt)
            .or_else(|_| time::PrimitiveDateTime::parse(&stamp, &fmt).map(|dt| dt.assume_utc()))
            .context("Invalid history timestamp")?;
        data.history.push((at.unix_timestamp(), command.clone()));
        let date = stamp.split('T').next().context("Missing date")?;
        let parsed = time::Date::parse(
            date,
            &time::format_description::well_known::Iso8601::DEFAULT,
        )
        .map_err(|_| anyhow::anyhow!("Invalid history date"))?;
        *data
            .daily
            .entry(parsed.to_string())
            .or_default()
            .entry(command)
            .or_default() += 1;
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dest.parent().unwrap_or(Path::new(".")))?;
    serde_json::to_writer(&mut tmp, &data)?;
    File::sync_all(tmp.as_file())?;
    tmp.persist_noclobber(dest)?;
    println!(
        "Imported {} keys and {} applications. Skipped {skipped} unsupported presets.",
        data.keys.len(),
        data.apps.len()
    );
    Ok(())
}

#[test]
fn migration_preserves_access_and_refuses_overwrite() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for (file, body) in [
        (
            "keys",
            r#"{"one":{"used":true,"user_id":17,"redemption_order":4},"two":{"used":false,"user_id":null}}"#,
        ),
        (
            "applications",
            r#"[{"id":1,"user_id":17,"reason":"a","heard_from":"b","invited_by":"c","what_is":"d","status":"accepted","reviewed_by":"moderator"}]"#,
        ),
        (
            "stats",
            r#"{"errors":{"convert":2},"commands":{"convert":4},"users":{"17":{"commands":4,"username":"example"}}}"#,
        ),
        ("history", r#"[["convert","2026-02-01T10:12:30",10]]"#),
        (
            "presets",
            r#"{"one":{"owner":17,"steps":["nobass","convert","ogg"]},"two":{"owner":17,"steps":["unknown"]}}"#,
        ),
    ] {
        std::fs::write(root.join(format!("{file}.json")), body)?;
    }
    let output = root.join("state.json");
    import(root, &output)?;
    assert!(import(root, &output).is_err());
    let mut data: Data = read(root, "state.json")?;
    assert!(data.redeem("one", 19).is_err());
    data.redeem("two", 19)?;
    assert_eq!(data.apps[0].decision, "accept");
    assert_eq!(
        data.apps[0].review.reviewed_by.as_deref(),
        Some("moderator")
    );
    assert_eq!(data.profiles[&17].username.as_deref(), Some("example"));
    assert_eq!(data.key_info["two"].redemption_order, Some(5));
    assert_eq!(data.users[&17], 4);
    assert_eq!(data.history.len(), 1);
    assert_eq!(data.errors["convert"], 2);
    assert_eq!(data.daily["2026-02-01"]["convert"], 1);
    assert_eq!(data.presets[&17].len(), 1);
    Ok(())
}
