use crate::{audio, state::*};
use anyhow::{Context as _, Result, bail, ensure};
use serenity::{
    all::{
        Context, CreateAllowedMentions, CreateAttachment, CreateMessage, EventHandler, Message,
        Ready, RoleId, UserId,
    },
    async_trait,
};
use std::time::Duration;
use tokio::sync::oneshot;

#[derive(Clone)]
pub struct Bot {
    pub state: Shared,
    pub owner: u64,
    pub guild: u64,
    pub channel: u64,
    pub role: u64,
}
const HELP:&str="**Cinnamon** · https://github.com/1012020/cinnamon
Attach audio or supply a Discord attachment URL.
!convert [ogg|mp3|wav|m4a|flac|opus|aac|wma] · !intro (main then intro) · !createchannels 1–32
!2db · !nobass · !normalize · !compress · !loud · !loudv2
Warning — loud and loudv2 intentionally clip the signal. Lower playback volume first.
!download <YouTube or SoundCloud URL> · !cancel
!createpreset <name> <effects...> · !presets · !preset <name> · !presetdelete <name>
!apply · !redeem <key> (DM only) · !stats [day|week|month|all] · !status
Add --external to allow public file hosting for oversized outputs.
Owner commands in DMs — !listapps · !showapp <id> · !decideapp <id> accept|reject · !genkey [count] · !postkeys · !whois <user ID> · !revoke <user ID>";
const QUESTIONS: [&str; 5] = [
    "You may only apply once. Type yes to continue or !cancel to stop.",
    "Why do you want to join Cinnamon?",
    "Where did you hear about Cinnamon?",
    "Who invited you and why?",
    "What is Cinnamon?",
];

fn suggest(query: &str) -> String {
    let mut best = (3, "");
    if (2..=16).contains(&query.len()) && query.bytes().all(|b| b.is_ascii_alphanumeric()) {
        for name in HELP
            .split('!')
            .skip(1)
            .filter_map(|s| s.split_whitespace().next())
        {
            let mut row: Vec<_> = (0..=name.len()).collect();
            for (i, a) in query.bytes().enumerate() {
                let mut diagonal = row[0];
                row[0] = i + 1;
                for (j, b) in name.bytes().enumerate() {
                    let cost = (diagonal + usize::from(a != b)).min(1 + row[j].min(row[j + 1]));
                    diagonal = std::mem::replace(&mut row[j + 1], cost);
                }
            }
            best = best.min((row[name.len()], name));
        }
    }
    if best.0 <= 2 && !best.1.is_empty() {
        format!("Did you mean !{}? Try !help.", best.1)
    } else {
        "Unknown command. Try !help.".into()
    }
}

#[test]
fn suggests_without_executing() {
    assert!(suggest("conver").contains("!convert"));
    assert!(!suggest("unrelated").contains("!convert"));
}

fn reply(text: &str) -> CreateMessage {
    CreateMessage::new()
        .content(text.chars().take(1900).collect::<String>())
        .allowed_mentions(CreateAllowedMentions::new())
}
#[async_trait]
impl EventHandler for Bot {
    async fn ready(&self, _: Context, r: Ready) {
        println!(
            "Connected as {} · https://github.com/1012020/cinnamon",
            r.user.name
        );
    }
    async fn message(&self, ctx: Context, m: Message) {
        if m.author.bot {
            return;
        }
        if m.guild_id.is_some()
            && (m.guild_id.map(|g| g.get()) != Some(self.guild)
                || m.channel_id.get() != self.channel)
        {
            return;
        }
        let result = self.handle(&ctx, &m).await;
        let text = match result {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Command failed: {e}");
                "Command failed. Check !help, your inputs and bot permissions.".into()
            }
        };
        if !text.is_empty() {
            let _ = m.channel_id.send_message(&ctx.http, reply(&text)).await;
        }
    }
}
impl Bot {
    fn answer(&self, user: u64, text: &str) -> Result<String> {
        let mut state = self.state.lock().unwrap();
        let Some(draft) = state.drafts.get_mut(&user) else {
            return Ok(String::new());
        };
        if draft.is_empty() && !text.eq_ignore_ascii_case("yes") {
            return Ok(QUESTIONS[0].into());
        }
        if text.is_empty() || text.chars().count() > 400 {
            return Ok("Use 1–400 characters.".into());
        }
        if draft.len() < 4 {
            draft.push(text.into());
            return Ok(QUESTIONS[draft.len()].into());
        }
        let mut answers = draft[1..].to_vec();
        answers.push(text.into());
        state.update(|d| {
            d.apps.push(Application {
                user,
                answers,
                decision: "pending".into(),
            });
            Ok(())
        })?;
        state.drafts.remove(&user);
        Ok("Application submitted.".into())
    }
    async fn role(&self, http: &serenity::http::Http, user: u64, add: bool) -> Result<()> {
        let m = serenity::all::GuildId::new(self.guild)
            .member(http, UserId::new(user))
            .await?;
        if add {
            m.add_role(http, RoleId::new(self.role)).await?
        } else {
            m.remove_role(http, RoleId::new(self.role)).await?
        }
        Ok(())
    }
    pub async fn review(
        &self,
        http: &serenity::http::Http,
        index: usize,
        choice: &str,
    ) -> Result<()> {
        let _guard = crate::ACCESS.lock().await;
        ensure!(matches!(choice, "accept" | "reject"));
        let app = self
            .state
            .lock()
            .unwrap()
            .data
            .apps
            .get(index)
            .cloned()
            .context("application")?;
        ensure!(app.decision == "pending");
        if choice == "accept" {
            self.role(http, app.user, true).await?;
        }
        self.state.lock().unwrap().update(|d| {
            d.apps[index].decision = choice.into();
            Ok(())
        })?;
        let _ = UserId::new(app.user)
            .dm(http, reply(&format!("Application decision — {choice}")))
            .await;
        Ok(())
    }
    async fn handle(&self, c: &Context, m: &Message) -> Result<String> {
        let id = m.author.id.get();
        let dm = m.guild_id.is_none();
        let Some(line) = m.content.strip_prefix('!') else {
            return if dm {
                self.answer(id, m.content.trim())
            } else {
                Ok(String::new())
            };
        };
        let mut words = line.split_whitespace();
        let command = words.next().unwrap_or("").to_ascii_lowercase();
        let cmd = command.as_str();
        let mut args: Vec<_> = words.collect();
        let first = args.first().copied().unwrap_or("");
        let media = audio::EFFECTS.contains(&cmd)
            || matches!(
                cmd,
                "download" | "convert" | "intro" | "createchannels" | "preset"
            );
        let admin = matches!(
            cmd,
            "genkey" | "postkeys" | "whois" | "revoke" | "listapps" | "showapp" | "decideapp"
        );
        if admin && (id != self.owner || !dm) {
            return Ok("Owner DMs only.".into());
        }
        if dm && media {
            return Ok("Use the configured server channel for audio.".into());
        }
        if !admin
            && !media
            && !matches!(
                cmd,
                "help"
                    | "cmds"
                    | "commands"
                    | "preview"
                    | "apply"
                    | "redeem"
                    | "cancel"
                    | "stats"
                    | "status"
                    | "createpreset"
                    | "presets"
                    | "presetdelete"
            )
        {
            return Ok(suggest(cmd));
        }
        self.state.lock().unwrap().update(|d| {
            d.record(id, cmd);
            Ok(())
        })?;
        match cmd {
            "help" | "cmds" | "commands" | "preview" => Ok(HELP.into()),
            "cancel" => {
                let mut s = self.state.lock().unwrap();
                let stopped = s.jobs.remove(&id).is_some_and(|tx| tx.send(()).is_ok())
                    | s.drafts.remove(&id).is_some();
                Ok(if stopped {
                    "Cancelled."
                } else {
                    "Nothing active."
                }
                .into())
            }
            "status" => {
                let jobs = self.state.lock().unwrap().jobs.len();
                Ok(format!(
                    "Online · {jobs} active jobs\n{}",
                    crate::providers::status().await
                ))
            }
            "stats" => Ok(serde_json::to_string_pretty(
                &self.state.lock().unwrap().data.stats(first)?,
            )?),
            "apply" => {
                if self
                    .state
                    .lock()
                    .unwrap()
                    .data
                    .apps
                    .iter()
                    .any(|a| a.user == id)
                {
                    return Ok("Already applied.".into());
                }
                m.author.dm(&c.http, reply(QUESTIONS[0])).await?;
                self.state.lock().unwrap().drafts.insert(id, vec![]);
                Ok(if dm { "" } else { "Check your DMs." }.into())
            }
            "genkey" | "postkeys" => self.state.lock().unwrap().update(|d| {
                if cmd == "genkey" {
                    let n = if first.is_empty() {
                        1
                    } else {
                        first.parse::<usize>()?
                    };
                    ensure!((1..=40).contains(&n));
                    let keys: Vec<_> = (0..n).map(|_| uuid::Uuid::new_v4().to_string()).collect();
                    for k in &keys {
                        d.keys.insert(k.clone(), None);
                    }
                    Ok(keys.join("\n"))
                } else {
                    Ok(format!(
                        "Unused keys\n{}",
                        d.keys
                            .iter()
                            .filter(|(_, v)| v.is_none())
                            .take(40)
                            .map(|(k, _)| k.as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    ))
                }
            }),
            "redeem" | "revoke" | "decideapp" => {
                if !dm {
                    return Ok("Please DM this command.".into());
                }
                let _guard = if cmd == "decideapp" {
                    None
                } else {
                    Some(crate::ACCESS.lock().await)
                };
                if cmd == "redeem" {
                    {
                        let mut test = self.state.lock().unwrap().data.clone();
                        test.redeem(first, id)?;
                    }
                    self.role(&c.http, id, true).await?;
                    self.state.lock().unwrap().update(|d| d.redeem(first, id))?;
                } else if cmd == "revoke" {
                    let user = first.parse::<u64>()?;
                    ensure!(user != 0);
                    self.role(&c.http, user, false).await?;
                    self.state.lock().unwrap().update(|d| {
                        d.keys.retain(|_, v| *v != Some(user));
                        Ok(())
                    })?;
                } else {
                    let index = first
                        .parse::<usize>()?
                        .checked_sub(1)
                        .context("invalid index")?;
                    let choice = *args.get(1).context("decision")?;
                    self.review(&c.http, index, choice).await?;
                }
                Ok("Done.".into())
            }
            "whois" => {
                let user = first.parse::<u64>()?;
                let s = self.state.lock().unwrap();
                Ok(format!(
                    "Key redeemed — {} · Commands — {}",
                    s.data.keys.values().any(|v| *v == Some(user)),
                    s.data.users.get(&user).unwrap_or(&0)
                ))
            }
            "listapps" | "showapp" => {
                let s = self.state.lock().unwrap();
                if cmd == "listapps" {
                    Ok(format!(
                        "Applications\n{}",
                        s.data
                            .apps
                            .iter()
                            .enumerate()
                            .rev()
                            .take(35)
                            .map(|(i, a)| format!("{} · {} · {}", i + 1, a.user, a.decision))
                            .collect::<Vec<_>>()
                            .join("\n")
                    ))
                } else {
                    let a = s
                        .data
                        .apps
                        .get(first.parse::<usize>()?.saturating_sub(1))
                        .context("application")?;
                    Ok(format!(
                        "{} · {}\n{}",
                        a.user,
                        a.decision,
                        a.answers.join("\n")
                    ))
                }
            }
            "createpreset" | "presetdelete" | "presets" => self.state.lock().unwrap().update(|d| {
                let p = d.presets.entry(id).or_default();
                if cmd == "presets" {
                    return Ok(format!(
                        "Presets\n{}",
                        p.iter()
                            .map(|(k, v)| format!("{k} — {}", v.join(" ")))
                            .collect::<Vec<_>>()
                            .join("\n")
                    ));
                }
                ensure!(
                    !first.is_empty()
                        && first.len() <= 32
                        && first.chars().all(|c| c.is_alphanumeric() || c == '_')
                );
                if cmd == "presetdelete" {
                    p.remove(first).context("preset")?;
                } else {
                    audio::preset(&args[1..])?;
                    p.insert(
                        first.into(),
                        args[1..].iter().map(|s| s.to_string()).collect(),
                    );
                }
                Ok("Saved.".into())
            }),
            _ => {
                let (tx, rx) = oneshot::channel();
                {
                    let mut s = self.state.lock().unwrap();
                    if s.jobs.contains_key(&id) || s.jobs.len() >= 4 {
                        return Ok("Busy. Wait or use !cancel.".into());
                    }
                    s.jobs.insert(id, tx);
                }
                let result = tokio::select! {
                _=rx=>return Ok(String::new()),
                res=tokio::time::timeout(Duration::from_secs(180),self.audio(c,m,cmd,&mut args))=>res
                };
                {
                    let mut s = self.state.lock().unwrap();
                    if s.jobs.get(&id).is_some_and(|tx| tx.is_closed()) {
                        s.jobs.remove(&id);
                    }
                }
                result??;
                Ok(String::new())
            }
        }
    }
    async fn audio(&self, c: &Context, m: &Message, cmd: &str, args: &mut Vec<&str>) -> Result<()> {
        let dir = tempfile::tempdir()?;
        let external = args.contains(&"--external");
        args.retain(|s| *s != "--external");
        let mut ext = "mp3";
        let mut channels = None;
        let mut chain = vec![];
        if cmd == "convert" {
            let arg = args
                .iter()
                .position(|s| !s.starts_with("https://"))
                .map(|pos| args.remove(pos))
                .unwrap_or("ogg");
            ext = audio::format_name(arg).context("Unsupported format")?;
        } else if matches!(cmd, "createchannels" | "preset") {
            let pos = args
                .iter()
                .position(|s| !s.starts_with("https://"))
                .context("missing parameter")?;
            let arg = args.remove(pos);
            match cmd {
                "createchannels" => {
                    channels = Some(arg.parse()?);
                    ext = "ogg"
                }
                _ => {
                    chain = self
                        .state
                        .lock()
                        .unwrap()
                        .data
                        .presets
                        .get(&m.author.id.get())
                        .and_then(|p| p.get(arg))
                        .cloned()
                        .context("preset")?
                }
            }
        } else if audio::EFFECTS.contains(&cmd) {
            chain.push(cmd.into());
        }
        let steps = chain.iter().map(String::as_str).collect::<Vec<_>>();
        let mut n = steps.len();
        if cmd == "preset" {
            (ext, n) = audio::preset(&steps)?;
        }
        if !audio::FORMATS.contains(&ext) {
            bail!("format")
        }
        let urls: Vec<_> = m
            .attachments
            .iter()
            .map(|a| a.url.as_str())
            .chain(args.iter().copied())
            .collect();
        ensure!(urls.len() == if cmd == "intro" { 2 } else { 1 });
        if cmd == "intro" || audio::EFFECTS.contains(&cmd) {
            ext = audio::source_format(urls[0]);
            if cmd == "compress" && !matches!(ext, "ogg" | "m4a") {
                ext = "mp3";
            }
        }
        let src = audio::fetch(dir.path(), 0, urls[0], cmd == "download").await?;
        let intro = if cmd == "intro" {
            Some(audio::fetch(dir.path(), 1, urls[1], false).await?)
        } else {
            None
        };
        let out = dir.path().join(format!("cinnamon.{ext}"));
        audio::render(&src, intro.as_deref(), &steps[..n], channels, &out).await?;
        if out.metadata()?.len() > audio::LIMIT {
            let text = if external {
                let url = crate::providers::upload(&out).await?;
                format!("Temporary public download — <{url}>")
            } else {
                "Over 10 MiB. Try !compress or add --external to allow public hosting on Litterbox, Tmpfiles or Tempfile.".into()
            };
            m.channel_id.send_message(&c.http, reply(&text)).await?;
            return Ok(());
        }
        m.channel_id
            .send_message(
                &c.http,
                reply("Cinnamon · <https://github.com/1012020/cinnamon>")
                    .add_file(CreateAttachment::path(out).await?),
            )
            .await?;
        Ok(())
    }
}
