use anyhow::{Context, Result, ensure};
use serenity::all::{ChannelId, GuildId, Http, Permissions, RoleId, UserId};
use std::{env, time::Duration};

async fn discord() -> Result<()> {
    let required = [
        "DISCORD_BOT_TOKEN",
        "ALLOWED_GUILD_ID",
        "ALLOWED_CHANNEL_ID",
        "ACCESS_ROLE_ID",
        "OWNER_ID",
    ];
    let missing: Vec<_> = required
        .into_iter()
        .filter(|k| env::var(k).map_or(true, |v| v.trim().is_empty()))
        .collect();
    ensure!(missing.is_empty(), "Missing {}", missing.join(", "));
    let guild_id = GuildId::new(crate::id("ALLOWED_GUILD_ID")?);
    let channel_id = ChannelId::new(crate::id("ALLOWED_CHANNEL_ID")?);
    let role_id = RoleId::new(crate::id("ACCESS_ROLE_ID")?);
    let owner = UserId::new(crate::id("OWNER_ID")?);
    let http = Http::new(&env::var("DISCORD_BOT_TOKEN")?);
    let bot = http
        .get_current_user()
        .await
        .context("Discord account lookup failed")?;
    ensure!(bot.bot, "Expected a bot account");
    let guild = http
        .get_guild(guild_id)
        .await
        .context("Discord server unavailable")?;
    let member = http
        .get_member(guild_id, bot.id)
        .await
        .context("Cannot read bot membership")?;
    let channel = http
        .get_channel(channel_id)
        .await
        .context("Cannot read channel")?
        .guild()
        .context("Expected a server channel")?;
    ensure!(
        channel.guild_id == guild_id,
        "Channel belongs to another server"
    );
    let permissions = guild.user_permissions_in(&channel, &member);
    ensure!(
        permissions.contains(
            Permissions::VIEW_CHANNEL | Permissions::SEND_MESSAGES | Permissions::ATTACH_FILES
        ),
        "Bot needs channel access, message and attachment permissions"
    );
    ensure!(
        permissions.contains(Permissions::MANAGE_ROLES),
        "Bot needs Manage Roles"
    );
    let role = guild.roles.get(&role_id).context("Access role missing")?;
    ensure!(
        !role.managed && role.id.get() != guild_id.get(),
        "Access role cannot be assigned"
    );
    ensure!(
        member
            .roles
            .iter()
            .filter_map(|id| guild.roles.get(id))
            .any(|r| r.position > role.position),
        "Move the bot role above the access role"
    );
    http.get_member(guild_id, owner)
        .await
        .context("Cannot confirm configured owner membership")?;
    Ok(())
}
pub async fn check() -> Result<()> {
    let (hosts, result) = tokio::join!(
        crate::providers::status(),
        tokio::time::timeout(Duration::from_secs(25), discord())
    );
    println!("Provider homepages (GET only)\n{hosts}");
    match result {
        Ok(Ok(())) => println!(
            "Discord account, membership, channel permissions and role hierarchy checked. No messages sent or roles changed."
        ),
        Ok(Err(e)) => anyhow::bail!("Discord check incomplete. {e}"),
        Err(_) => anyhow::bail!("Discord check timed out"),
    }
    Ok(())
}
