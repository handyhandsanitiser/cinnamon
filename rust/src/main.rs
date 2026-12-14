mod audio;
mod bot;
mod state;
use anyhow::{Result, ensure};
use serenity::all::{Client, GatewayIntents};
use std::{env, path::Path};
static ACCESS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
fn id(name: &str) -> Result<u64> {
    let v = env::var(name)
        .map_err(|_| anyhow::anyhow!("Missing {name}"))?
        .parse()?;
    ensure!(v != 0);
    Ok(v)
}
#[tokio::main]
async fn main() -> Result<()> {
    println!("Cinnamon by 1012020 · https://github.com/1012020/cinnamon");
    let args: Vec<_> = env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "render") {
        ensure!(
            args.len() >= 3,
            "render INPUT OUTPUT [effects... | intro FILE | channels N]"
        );
        let mut effects: Vec<_> = args[3..].iter().map(String::as_str).collect();
        let mut intro = None;
        let mut channels = None;
        match effects.as_slice() {
            ["intro", p] => {
                intro = Some(Path::new(*p));
                effects.clear()
            }
            ["channels", n] => {
                channels = Some(n.parse()?);
                effects.clear()
            }
            _ => {}
        }
        return audio::render(
            Path::new(&args[1]),
            intro,
            &effects,
            channels,
            Path::new(&args[2]),
        )
        .await;
    }
    let state = state::State::load()?;
    if let Ok(token) = env::var("ADMIN_TOKEN")
        && !token.is_empty()
    {
        state::dashboard(state.clone(), token)?;
    }
    if args.first().is_some_and(|s| s == "dashboard") {
        ensure!(env::var("ADMIN_TOKEN").is_ok_and(|s| !s.is_empty()));
        tokio::signal::ctrl_c().await?;
        return Ok(());
    }
    let bot = bot::Bot {
        state,
        owner: id("OWNER_ID")?,
        guild: id("ALLOWED_GUILD_ID")?,
        channel: id("ALLOWED_CHANNEL_ID")?,
        role: id("ACCESS_ROLE_ID")?,
    };
    let mut client = Client::builder(
        env::var("DISCORD_BOT_TOKEN")?,
        GatewayIntents::non_privileged() | GatewayIntents::MESSAGE_CONTENT,
    )
    .event_handler(bot)
    .await?;
    client.start().await?;
    Ok(())
}
