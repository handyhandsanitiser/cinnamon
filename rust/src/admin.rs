use crate::state::{Data, Reviewer, Shared};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use serenity::all::{
    ActivityData, ChannelId, CreateAllowedMentions, CreateMessage, OnlineStatus, UserId,
};

const LOCAL: &[&str] = &[
    "generate_keys",
    "delete_key",
    "backup_keys",
    "clear_logs",
    "reset_stats",
];
const LIVE: &[&str] = &[
    "set_presence",
    "send_message",
    "cancel_task",
    "post_keys",
    "shutdown_bot",
];

pub fn actions(online: bool) -> Vec<&'static str> {
    let mut actions = LOCAL.to_vec();
    if online {
        actions.extend_from_slice(LIVE)
    }
    actions
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Request {
    pub action: String,
    count: Option<usize>,
    key: String,
    user_id: Value,
    channel_id: Value,
    status: String,
    text: String,
    message: String,
    #[serde(alias = "id")]
    pub app_id: usize,
    pub decision: String,
}
fn id(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|v| *v > 0)
}

impl Data {
    pub fn key_list(&self) -> Value {
        json!(self.keys.iter().map(|(key,user)|json!({
 "key":key,"used":user.is_some(),"user_id":user.map(|u|u.to_string()),"info":self.key_info.get(key)
 })).collect::<Vec<_>>())
    }
    pub fn key_backup(&self) -> Value {
        Value::Object(
            self.keys
                .iter()
                .map(|(k, u)| {
                    let mut entry =
                        serde_json::to_value(self.key_info.get(k).cloned().unwrap_or_default())
                            .unwrap();
                    entry["used"] = json!(u.is_some());
                    entry["user_id"] = json!(u);
                    (k.clone(), entry)
                })
                .collect(),
        )
    }

    pub fn generate(&mut self, count: usize) -> Result<Vec<String>> {
        ensure!(
            (1..=1000).contains(&count),
            "Count must be between 1 and 1000"
        );
        let keys: Vec<_> = (0..count)
            .map(|_| uuid::Uuid::new_v4().to_string())
            .collect();
        for key in &keys {
            self.keys.insert(key.clone(), None);
            self.key_info.entry(key.clone()).or_default().created_at =
                Some(crate::state::timestamp());
        }
        Ok(keys)
    }
    pub fn unused(&self) -> String {
        self.keys
            .iter()
            .filter(|(_, v)| v.is_none())
            .take(40)
            .map(|(k, _)| k.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn application(index: usize, a: &crate::state::Application, online: bool) -> Value {
    json!({"id":index+1,"user":a.user.to_string(),"user_id":a.user.to_string(),"decision":a.decision,
 "status":match a.decision.as_str(){"accept"=>"accepted","reject"=>"rejected",other=>other},
 "review":a.review,"created_at":a.review.created_at,"username":a.review.username,
 "reviewed_by":a.review.reviewed_by,"reviewed_at":a.review.reviewed_at,
 "reason":a.answers.first(),"heard_from":a.answers.get(1),"invited_by":a.answers.get(2),"what_is":a.answers.get(3),"answers":a.answers,"can_review":online&&a.decision=="pending"})
}

pub async fn execute(state: &Shared, reviewer: Option<&Reviewer>, r: Request) -> Result<Value> {
    let ok = json!({"success":true});
    match r.action.as_str() {
        "generate_keys" => {
            let keys = state
                .lock()
                .unwrap()
                .update(|d| d.generate(r.count.unwrap_or(1)))?;
            return Ok(json!({"success":true,"generated_keys":keys}));
        }
        "delete_key" => {
            let _guard = crate::ACCESS.lock().await;
            state.lock().unwrap().update(|d| {
                ensure!(
                    d.keys.get(&r.key) == Some(&None),
                    "Only unused keys can be deleted. Revoke redeemed keys in Discord."
                );
                d.keys.remove(&r.key);
                d.key_info.remove(&r.key);
                Ok(())
            })?;
            return Ok(ok);
        }
        "backup_keys" => {
            let mut tmp = tempfile::NamedTempFile::new_in(".")?;
            serde_json::to_writer(&mut tmp, &state.lock().unwrap().data.key_backup())?;
            tmp.as_file().sync_all()?;
            let name = format!("keys-backup-{}.json", uuid::Uuid::new_v4());
            tmp.persist_noclobber(&name)?;
            return Ok(json!({"success":true,"file":name}));
        }
        "clear_logs" | "reset_stats" => {
            state.lock().unwrap().update(|d| {
                if r.action == "clear_logs" {
                    d.logs.clear()
                } else {
                    d.counts.clear();
                    d.errors.clear();
                    d.users.clear();
                    d.profiles.clear();
                    d.daily.clear();
                    d.history.clear();
                }
                Ok(())
            })?;
            return Ok(ok);
        }
        _ => {}
    }
    let (bot, http, manager) = reviewer.context("Start the Discord bot first")?;
    let message = |text: String| {
        CreateMessage::new()
            .content(text)
            .allowed_mentions(CreateAllowedMentions::new())
    };
    match r.action.as_str() {
        "decide" => {
            bot.review(
                http,
                r.app_id.checked_sub(1).context("Invalid application")?,
                &r.decision,
                "dashboard",
            )
            .await?
        }
        "cancel_task" => {
            let user = id(&r.user_id).context("Invalid user")?;
            ensure!(
                state
                    .lock()
                    .unwrap()
                    .jobs
                    .remove(&user)
                    .is_some_and(|tx| tx.send(()).is_ok()),
                "Job no longer active"
            );
        }
        "send_message" => {
            ensure!(
                r.channel_id.is_null() || id(&r.channel_id) == Some(bot.channel),
                "Only the configured channel is available"
            );
            ensure!(
                !r.message.trim().is_empty() && r.message.chars().count() <= 2000,
                "Message length must be 1 to 2000"
            );
            ChannelId::new(bot.channel)
                .send_message(http, message(r.message))
                .await?;
        }
        "post_keys" => {
            let keys = state.lock().unwrap().data.unused();
            ensure!(!keys.is_empty(), "No unused keys");
            UserId::new(bot.owner).dm(http, message(keys)).await?;
        }
        "shutdown_bot" => {
            ensure!(
                state.lock().unwrap().jobs.is_empty(),
                "Cancel active jobs first"
            );
            manager.shutdown_all().await;
        }
        "set_presence" => {
            let s = state.lock().unwrap();
            let shard = s.shard.as_ref().context("Discord is still connecting")?;
            let status = match r.status.as_str() {
                "online" | "" => OnlineStatus::Online,
                "idle" => OnlineStatus::Idle,
                "dnd" => OnlineStatus::DoNotDisturb,
                "invisible" => OnlineStatus::Invisible,
                _ => bail!("Invalid status"),
            };
            let activity = (!r.text.is_empty())
                .then(|| ActivityData::playing(r.text.chars().take(128).collect::<String>()));
            shard.set_presence(activity, status);
        }
        _ => bail!("Unknown action"),
    }
    Ok(ok)
}
