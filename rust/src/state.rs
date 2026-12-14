use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{BTreeMap as Map, VecDeque},
    path::Path,
    sync::{Arc, Mutex},
};
use tiny_http::{Header, Response, Server};
use tokio::sync::oneshot;

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Data {
    #[serde(default)]
    pub daily: Map<String, Map<String, u64>>,
    pub presets: Map<u64, Map<String, Vec<String>>>,
    pub keys: Map<String, Option<u64>>,
    pub apps: Vec<Application>,
    pub counts: Map<String, u64>,
    pub users: Map<u64, u64>,
    pub logs: VecDeque<(u64, u64, String)>,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Application {
    pub user: u64,
    pub answers: Vec<String>,
    pub decision: String,
}
impl Data {
    pub fn redeem(&mut self, key: &str, user: u64) -> Result<()> {
        ensure!(
            !self.keys.values().any(|v| *v == Some(user)),
            "Already redeemed."
        );
        ensure!(self.keys.get(key) == Some(&None), "Invalid or used key.");
        self.keys.insert(key.into(), Some(user));
        Ok(())
    }
    pub fn record(&mut self, user: u64, name: &str) {
        let today = time::OffsetDateTime::now_utc().date().to_string();
        *self
            .daily
            .entry(today)
            .or_default()
            .entry(name.into())
            .or_default() += 1;
        *self.counts.entry(name.into()).or_default() += 1;
        *self.users.entry(user).or_default() += 1;
        let now = std::time::UNIX_EPOCH
            .elapsed()
            .unwrap_or_default()
            .as_secs();
        self.logs.push_front((now, user, name.into()));
        self.logs.truncate(200);
    }
    pub fn stats(&self, period: &str) -> Result<Map<String, u64>> {
        let days = match period {
            "day" | "today" => 1,
            "week" => 7,
            "month" => 30,
            "all" | "" => return Ok(self.counts.clone()),
            _ => anyhow::bail!("Use day, week, month or all"),
        };
        let today = time::OffsetDateTime::now_utc().date();
        let start = (today - time::Duration::days(days - 1)).to_string();
        let mut totals = Map::new();
        for (_, counts) in self.daily.range(start..=today.to_string()) {
            for (cmd, n) in counts {
                *totals.entry(cmd.clone()).or_default() += n;
            }
        }
        Ok(totals)
    }
}
#[derive(Default)]
pub struct State {
    pub data: Data,
    pub drafts: Map<u64, Vec<String>>,
    pub jobs: Map<u64, oneshot::Sender<()>>,
}
pub type Shared = Arc<Mutex<State>>;
impl State {
    pub fn load() -> Result<Shared> {
        let mut s = Self::default();
        if Path::new("state.json").try_exists()? {
            s.data = serde_json::from_reader(std::fs::File::open("state.json")?)?;
        }
        Ok(Arc::new(Mutex::new(s)))
    }
    pub fn update<T>(&mut self, f: impl FnOnce(&mut Data) -> Result<T>) -> Result<T> {
        let mut next = self.data.clone();
        let val = f(&mut next)?;
        let mut tmp = tempfile::NamedTempFile::new_in(".")?;
        serde_json::to_writer(&mut tmp, &next)?;
        tmp.as_file().sync_all()?;
        tmp.persist("state.json")?;
        self.data = next;
        Ok(val)
    }
}

type Reviewer = (crate::bot::Bot, Arc<serenity::http::Http>);
pub fn dashboard(state: Shared, token: String, reviewer: Option<Reviewer>) -> Result<()> {
    let runtime = tokio::runtime::Handle::current();
    ensure!(
        token.len() >= 16,
        "Use at least 16 characters for ADMIN_TOKEN"
    );
    let server = Server::http("127.0.0.1:8080").map_err(|e| anyhow::anyhow!("{e}"))?;
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            let auth = req.headers().iter().any(|h| {
                h.field.equiv("Authorization") && h.value.as_str() == format!("Bearer {token}")
            });
            let (status, mime, body) = if req.url() == "/" {
                (
                    200,
                    "text/html; charset=utf-8",
                    include_str!("dashboard.html").to_string(),
                )
            } else if !auth {
                (401, "text/plain", "Unauthorized".into())
            } else if let Some(tail) = req.url().strip_prefix("/api/review/") {
                let pair = tail.split_once('/').and_then(|(id, choice)| {
                    Some((id.parse::<usize>().ok()?.checked_sub(1)?, choice))
                });
                match (req.method(), &reviewer, pair) {
                    (&tiny_http::Method::Post, Some((bot, http)), Some((index, choice))) => {
                        if runtime.block_on(bot.review(http, index, choice)).is_ok() {
                            (
                                200,
                                "application/json",
                                json!({"decision":choice}).to_string(),
                            )
                        } else {
                            (
                                409,
                                "text/plain",
                                "Check decision, application status and role permissions".into(),
                            )
                        }
                    }
                    _ => (
                        400,
                        "text/plain",
                        "Requires a running bot and valid decision".into(),
                    ),
                }
            } else {
                let mut s = state.lock().unwrap();
                let d = &s.data;
                let value = match req.url() {
                    "/api/health" => json!({"online":true,"review_enabled":reviewer.is_some()}),
                    "/api/stats" => json!({
                    "commands":d.counts.values().sum::<u64>(),
                    "users":d.users.len(),
                    "applications":d.apps.len(),
                    "unused_keys":d.keys.values().filter(|v|v.is_none()).count()
                    }),
                    "/api/commands" => json!(d.counts),
                    "/api/daily" => json!(d.daily),
                    "/api/users" => json!(d.users),
                    "/api/logs" => json!(
                        d.logs
                            .iter()
                            .map(|(t, id, name)| (t, id.to_string(), name))
                            .collect::<Vec<_>>()
                    ),
                    "/api/active-tasks" => {
                        json!(s.jobs.keys().map(u64::to_string).collect::<Vec<_>>())
                    }
                    "/api/applications" => json!(d.apps.iter().enumerate().map(|(i,a)|json!({
 "id":i+1,"user":a.user.to_string(),"decision":a.decision,
 "answers":a.answers,"can_review":reviewer.is_some()&&a.decision=="pending"
 })).collect::<Vec<_>>()),
                    p if p.starts_with("/api/cancel/")
                        && req.method() == &tiny_http::Method::Post =>
                    {
                        let sent = p[12..]
                            .parse::<u64>()
                            .ok()
                            .and_then(|id| s.jobs.remove(&id))
                            .is_some_and(|tx| tx.send(()).is_ok());
                        json!({"cancelled":sent})
                    }
                    _ => {
                        drop(s);
                        let _ = req.respond(Response::empty(404));
                        continue;
                    }
                };
                (200, "application/json", value.to_string())
            };
            let _ = req.respond(
                Response::from_string(body)
                    .with_status_code(status)
                    .with_header(Header::from_bytes("Content-Type", mime).unwrap())
                    .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap()),
            );
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn single_use() {
        let mut d = Data::default();
        d.keys.insert("a".into(), None);
        d.keys.insert("b".into(), None);
        assert!(d.redeem("unknown", 7).is_err());
        d.redeem("a", 7).unwrap();
        assert!(d.redeem("a", 8).is_err());
        assert!(d.redeem("b", 7).is_err());
        d.redeem("b", 8).unwrap();
    }
    #[test]
    fn persistence() {
        let mut d = Data::default();
        for _ in 0..201 {
            d.record(42, "convert");
        }
        d.presets
            .entry(42)
            .or_default()
            .insert("test".into(), vec!["2db".into()]);
        let restored: Data = serde_json::from_slice(&serde_json::to_vec(&d).unwrap()).unwrap();
        assert_eq!(restored.logs.len(), 200);
        assert_eq!(restored.users[&42], 201);
        assert_eq!(restored.presets[&42]["test"], ["2db"]);
    }
}
