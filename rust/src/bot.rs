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

#[async_trait]
trait ReviewService: Sync {
    async fn grant(&self, user: u64) -> Result<()>;
    async fn notify(&self, user: u64, choice: &str) -> Result<()>;
}
struct DiscordReview<'a>(&'a Bot, &'a serenity::http::Http);
#[async_trait]
impl ReviewService for DiscordReview<'_> {
    async fn grant(&self, user: u64) -> Result<()> {
        self.0.role(self.1, user, true).await
    }
    async fn notify(&self, user: u64, choice: &str) -> Result<()> {
        UserId::new(user)
            .dm(self.1, reply(&format!("Application decision — {choice}")))
            .await?;
        Ok(())
    }
}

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
!apply · !redeem <key> (DM only) · !stats [hour|day|week|month|all|graph] · !status
Add --external to allow public file hosting for oversized outputs.
Owner commands in DMs — !listapps · !showapp <id> · !decideapp <id> accept|reject · !genkey [count] · !postkeys · !whois <user ID> · !revoke <user ID>";
const QUESTIONS: [&str; 5] = [
    "You may only apply once. Type yes to continue or !cancel to stop.",
    "Why do you want to join Cinnamon?",
    "Where did you hear about Cinnamon?",
    "Who invited you and why?",
    "What is Cinnamon?",
];

const TIMEOUTS: [u64; 5] = [120, 300, 120, 180, 180];
pub struct Draft {
    token: uuid::Uuid,
    responses: Vec<String>,
    deadline: tokio::time::Instant,
}
impl Draft {
    fn new() -> Self {
        Self {
            token: uuid::Uuid::new_v4(),
            responses: vec![],
            deadline: tokio::time::Instant::now() + Duration::from_secs(TIMEOUTS[0]),
        }
    }
}

fn help(query: &str) -> String {
    let name = query.trim_start_matches('!').to_ascii_lowercase();
    let detail = match name.as_str() {
        "" | "help" | "commands" | "cmds" => return HELP.into(),
        "convert" => {
            "Attach a file and use !convert [format]. Defaults to Ogg. Also accepts MP3, WAV, FLAC, M4A, Opus, AAC or WMA."
        }
        "intro" => {
            "Attach the main track first and the intro second. The intro plays first. Both tracks use the higher sample rate."
        }
        "download" => "Use !download with a YouTube or SoundCloud link to get an MP3.",
        "createchannels" => {
            "Use !createchannels 8 to mix the input to mono and duplicate it into 8 Vorbis channels. Range 1 to 32."
        }
        "2db" => {
            "Remove frequencies below 10 Hz and set the peak to -2 dB with extra headroom for MP3 and Ogg."
        }
        "nobass" => "Apply a 300 Hz high-pass filter and boost the result by 4 dB.",
        "normalize" => "Normalize integrated loudness to -16 LUFS.",
        "compress" => "Use a 44.1 kHz sample rate and target 96 kbps. Output is MP3, Ogg or M4A.",
        "loud" | "loudv2" => {
            "Lower your volume first. Both effects intentionally clip. Loudv2 also applies vocal filtering, compression and saturation."
        }
        "preset" | "createpreset" | "presets" | "presetdelete" => {
            "Save a private chain with !createpreset voice nobass 2db convert ogg. Run !preset voice with an attachment. Use !presets to list or !presetdelete voice to remove it."
        }
        "stats" => {
            "Choose hour, day, week, month or all. Use !stats graph for the last 24 hourly buckets in UTC."
        }
        "apply" => {
            "Check your DMs and answer yes within two minutes. You have five minutes for the first question. Only one submission is allowed."
        }
        "cancel" => "Stop your current audio job or application draft.",
        "status" => "Check active jobs and provider response times.",
        "redeem" => "DM !redeem followed by your single-use key. Keep keys private.",
        "genkey" | "postkeys" | "revoke" | "whois" | "listapps" | "showapp" | "decideapp" => {
            return HELP.lines().last().unwrap_or_default().into();
        }
        _ => return suggest(&name),
    };
    format!("**!{name}**\n{detail}")
}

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
    async fn ready(&self, ctx: Context, r: Ready) {
        self.state.lock().unwrap().shard = Some(ctx.shard);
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
                if let Some(cmd) = m
                    .content
                    .strip_prefix('!')
                    .and_then(|s| s.split_whitespace().next())
                    .map(str::to_ascii_lowercase)
                {
                    let mut state = self.state.lock().unwrap();
                    if state.data.counts.contains_key(&cmd) {
                        let _ = state.update(|d| {
                            *d.errors.entry(cmd).or_default() += 1;
                            Ok(())
                        });
                    }
                }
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
    fn answer(&self, user: u64, username: &str, text: &str) -> Result<String> {
        Self::advance(&mut self.state.lock().unwrap(), user, username, Some(text))
    }
    fn advance(
        state: &mut State,
        user: u64,
        username: &str,
        answer: Option<&str>,
    ) -> Result<String> {
        let Some(draft) = state.drafts.get_mut(&user) else {
            return Ok(String::new());
        };
        let step = draft.responses.len();
        if answer.is_none() && step < 2 {
            state.drafts.remove(&user);
            return Ok("Timed out. Run !apply again when ready.".into());
        }
        let text = answer.unwrap_or("<no response>");
        if (step == 0 && !text.eq_ignore_ascii_case("yes")) || (step == 1 && text.is_empty()) {
            state.drafts.remove(&user);
            return Ok("Application cancelled.".into());
        }
        let draft = &mut draft.responses;
        if text.is_empty() || text.chars().count() > 400 {
            return Ok("Use 1–400 characters.".into());
        }
        if draft.len() < 4 {
            draft.push(text.into());
            let next = draft.len();
            state.drafts.get_mut(&user).unwrap().deadline =
                tokio::time::Instant::now() + Duration::from_secs(TIMEOUTS[next]);
            return Ok(QUESTIONS[next].into());
        }
        let mut answers = draft[1..].to_vec();
        answers.push(text.into());
        state.update(|d| {
            ensure!(!d.apps.iter().any(|a| a.user == user), "Already applied");
            d.apps.push(Application {
                review: Review {
                    username: Some(username.into()),
                    created_at: Some(timestamp()),
                    ..Default::default()
                },
                user,
                answers,
                decision: "pending".into(),
            });
            Ok(())
        })?;
        state.drafts.remove(&user);
        Ok("Application submitted.".into())
    }
    fn watch_application(&self, c: &Context, m: &Message, token: uuid::Uuid) {
        let state = self.state.clone();
        let http = c.http.clone();
        let user = m.author.clone();
        let id = user.id.get();
        tokio::spawn(async move {
            loop {
                let deadline = {
                    let s = state.lock().unwrap();
                    let Some(d) = s.drafts.get(&id).filter(|d| d.token == token) else {
                        return;
                    };
                    d.deadline
                };
                tokio::time::sleep_until(deadline).await;
                let response = {
                    let mut s = state.lock().unwrap();
                    let Some(d) = s.drafts.get(&id).filter(|d| d.token == token) else {
                        return;
                    };
                    if d.deadline != deadline {
                        continue;
                    }
                    match Self::advance(&mut s, id, &user.name, None) {
                        Ok(text) => text,
                        Err(_) => {
                            s.drafts.remove(&id);
                            "Could not save application. Run !apply again.".into()
                        }
                    }
                };
                if user.dm(&http, reply(&response)).await.is_err() {
                    let mut s = state.lock().unwrap();
                    if s.drafts.get(&id).is_some_and(|d| d.token == token) {
                        s.drafts.remove(&id);
                    }
                    return;
                }
            }
        });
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
        reviewer: &str,
    ) -> Result<()> {
        self.review_with(&DiscordReview(self, http), index, choice, reviewer)
            .await
    }
    async fn review_with(
        &self,
        service: &impl ReviewService,
        index: usize,
        choice: &str,
        reviewer: &str,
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
            service.grant(app.user).await?;
        }
        self.state.lock().unwrap().update(|d| {
            d.apps[index].decision = choice.into();
            d.apps[index].review.reviewed_by = Some(reviewer.into());
            d.apps[index].review.reviewed_at = Some(timestamp());
            Ok(())
        })?;
        // Discord may reject DMs. The role and decision have already been saved.
        let _ = service.notify(app.user, choice).await;
        Ok(())
    }
    async fn handle(&self, c: &Context, m: &Message) -> Result<String> {
        let id = m.author.id.get();
        let dm = m.guild_id.is_none();
        let Some(line) = m.content.strip_prefix('!') else {
            return if dm {
                self.answer(id, &m.author.name, m.content.trim())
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
            d.profiles.entry(id).or_default().username = Some(m.author.name.clone());
            Ok(())
        })?;
        match cmd {
            "help" | "cmds" | "commands" | "preview" => Ok(help(first)),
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
            "stats" => {
                let period = first.to_ascii_lowercase();
                let now = time::OffsetDateTime::now_utc().unix_timestamp();
                let report = self.state.lock().unwrap().data.report(&period, now)?;
                if period == "graph" {
                    let png = report.chart()?;
                    m.channel_id
                        .send_message(
                            &c.http,
                            reply(&report.text)
                                .add_file(CreateAttachment::bytes(png, "command-velocity.png")),
                        )
                        .await?;
                    Ok(String::new())
                } else {
                    Ok(report.text)
                }
            }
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
                let draft = Draft::new();
                let token = draft.token;
                {
                    let mut s = self.state.lock().unwrap();
                    if s.drafts.contains_key(&id) {
                        return Ok("Application in progress. Check your DMs or use !cancel.".into());
                    }
                    s.drafts.insert(id, draft);
                }
                if m.author.dm(&c.http, reply(QUESTIONS[0])).await.is_err() {
                    let mut s = self.state.lock().unwrap();
                    if s.drafts.get(&id).is_some_and(|d| d.token == token) {
                        s.drafts.remove(&id);
                    }
                    return Ok("Please enable DMs and try !apply again.".into());
                }
                self.watch_application(c, m, token);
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
                    Ok(d.generate(n)?.join("\n"))
                } else {
                    Ok(format!("Unused keys\n{}", d.unused()))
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
                    let user = first
                        .trim_start_matches("<@")
                        .trim_start_matches('!')
                        .trim_end_matches('>')
                        .parse::<u64>()?;
                    ensure!(user != 0);
                    if !self
                        .state
                        .lock()
                        .unwrap()
                        .data
                        .keys
                        .values()
                        .any(|v| *v == Some(user))
                    {
                        return Ok("No redeemed key for that member.".into());
                    }
                    self.role(&c.http, user, false).await?;
                    self.state.lock().unwrap().update(|d| {
                        d.keys.retain(|_, v| *v != Some(user));
                        d.key_info.retain(|key, _| d.keys.contains_key(key));
                        Ok(())
                    })?;
                } else {
                    let index = first
                        .parse::<usize>()?
                        .checked_sub(1)
                        .context("invalid index")?;
                    let choice = *args.get(1).context("decision")?;
                    self.review(&c.http, index, choice, &id.to_string()).await?;
                }
                Ok("Done.".into())
            }
            "whois" => {
                let user = first
                    .trim_start_matches("<@")
                    .trim_start_matches('!')
                    .trim_end_matches('>')
                    .parse::<u64>()?;
                ensure!(user > 0);
                let s = self.state.lock().unwrap();
                let d = &s.data;
                let profile = d.profiles.get(&user);
                let name = profile
                    .and_then(|p| p.username.as_deref())
                    .unwrap_or("Unknown");
                let last = profile
                    .and_then(|p| p.last_command.as_deref())
                    .unwrap_or("Never");
                let key = d.keys.iter().find(|(_, u)| **u == Some(user));
                let info = key.and_then(|(k, _)| d.key_info.get(k));
                let order = info
                    .and_then(|v| v.redemption_order)
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "Unknown".into());
                let when = info
                    .and_then(|v| v.redeemed_at.as_deref())
                    .unwrap_or("Unknown");
                let access = if key.is_some() {
                    format!("Redemption #{order} at {when}")
                } else {
                    "No key redeemed".into()
                };
                Ok(format!(
                    "{name} ({user})\nDiscord account created <t:{}:R>\n{access}\nCommands {} · Last command {last}",
                    ((user >> 22) + 1420070400000) / 1000,
                    d.users.get(&user).unwrap_or(&0)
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
                            .filter(|(_, a)| a.decision == "pending")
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
                        .get(
                            first
                                .parse::<usize>()?
                                .checked_sub(1)
                                .context("Invalid application")?,
                        )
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
                let name = first.to_lowercase();
                let existing = p.keys().find(|k| k.to_lowercase() == name).cloned();
                if cmd == "presetdelete" {
                    p.remove(&existing.context("preset")?);
                } else {
                    audio::preset(&args[1..], "mp3")?;
                    if let Some(old) = existing {
                        p.remove(&old);
                    }
                    p.insert(
                        name,
                        args[1..].iter().map(|s| s.to_ascii_lowercase()).collect(),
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
                        .and_then(|p| {
                            p.get(arg).or_else(|| {
                                p.iter()
                                    .find(|(k, _)| k.to_lowercase() == arg.to_lowercase())
                                    .map(|(_, v)| v)
                            })
                        })
                        .cloned()
                        .context("preset")?
                }
            }
        } else if audio::EFFECTS.contains(&cmd) {
            chain.push(cmd.into());
        }
        let steps = chain.iter().map(String::as_str).collect::<Vec<_>>();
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
        let out = if cmd == "preset" {
            let stages = audio::preset(&steps, audio::source_format(urls[0]))?;
            audio::run_preset(dir.path(), &src, &stages).await?
        } else {
            let out = dir.path().join(format!("cinnamon.{ext}"));
            audio::render(&src, intro.as_deref(), &steps, channels, &out).await?;
            out
        };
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

#[cfg(test)]
mod review_tests {
    use super::*;
    use std::sync::Mutex;
    #[derive(Default)]
    struct Mock {
        calls: Mutex<Vec<String>>,
        refuse_role: bool,
    }
    #[async_trait]
    impl ReviewService for Mock {
        async fn grant(&self, user: u64) -> Result<()> {
            self.calls.lock().unwrap().push(format!("grant {user}"));
            ensure!(!self.refuse_role, "Role unavailable");
            Ok(())
        }
        async fn notify(&self, user: u64, choice: &str) -> Result<()> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("notify {user} {choice}"));
            bail!("DMs disabled")
        }
    }
    #[tokio::test]
    async fn role_failure_retry_and_duplicate_review() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let bot = Bot {
            state: State::load_in(dir.path())?,
            owner: 1,
            guild: 2,
            channel: 3,
            role: 4,
        };
        for user in [51, 52] {
            bot.state.lock().unwrap().drafts.insert(user, Draft::new());
            for answer in ["yes", "one", "two", "three", "four"] {
                bot.answer(user, "tester", answer)?;
            }
        }
        let mut mock = Mock {
            refuse_role: true,
            ..Default::default()
        };
        assert!(
            bot.review_with(&mock, 0, "accept", "dashboard")
                .await
                .is_err()
        );
        assert_eq!(bot.state.lock().unwrap().data.apps[0].decision, "pending");
        mock.refuse_role = false;
        let (first, second) = tokio::join!(
            bot.review_with(&mock, 0, "accept", "dashboard"),
            bot.review_with(&mock, 0, "accept", "dashboard")
        );
        assert_ne!(first.is_ok(), second.is_ok());
        bot.review_with(&mock, 1, "reject", "owner").await?;
        assert_eq!(
            *mock.calls.lock().unwrap(),
            [
                "grant 51",
                "grant 51",
                "notify 51 accept",
                "notify 52 reject"
            ]
        );
        let saved = State::load_in(dir.path())?;
        let state = saved.lock().unwrap();
        let apps = &state.data.apps;
        assert_eq!(apps[0].decision, "accept");
        assert_eq!(apps[0].review.reviewed_by.as_deref(), Some("dashboard"));
        assert!(apps[0].review.reviewed_at.is_some());
        assert_eq!(apps[1].decision, "reject");
        assert_eq!(apps[1].answers, ["one", "two", "three", "four"]);
        Ok(())
    }
}
#[test]
fn application_timeout_rules() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let state = State::load_in(dir.path())?;
    let mut s = state.lock().unwrap();
    s.drafts.insert(7, Draft::new());
    Bot::advance(&mut s, 7, "test", Some("no"))?;
    assert!(Bot::advance(&mut s, 7, "test", None)?.is_empty());
    assert!(s.data.apps.is_empty());
    s.drafts.insert(7, Draft::new());
    Bot::advance(&mut s, 7, "test", Some("yes"))?;
    Bot::advance(&mut s, 7, "test", None)?;
    assert!(!s.drafts.contains_key(&7));
    s.drafts.insert(7, Draft::new());
    for answer in [Some("yes"), Some("reason"), None, None, None] {
        Bot::advance(&mut s, 7, "test", answer)?;
    }
    assert_eq!(s.data.apps.len(), 1);
    assert_eq!(
        s.data.apps[0].answers,
        ["reason", "<no response>", "<no response>", "<no response>"]
    );
    Ok(())
}
