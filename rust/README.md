# Cinnamon for Rust

Based on [Cinnamon by 1012020](https://github.com/1012020/cinnamon), from [handyhandsanitiser/cinnamon at 60d3f50](https://github.com/handyhandsanitiser/cinnamon/tree/60d3f50). Non-commercial use only. Preserve the visible credit in the bot and dashboard. See [LICENSE](../LICENSE).

## Run locally

Install Rust stable (edition 2024), FFmpeg with libvorbis and FFprobe. The Discord adapter also needs curl and yt-dlp on PATH. The Rust program runs these executables directly. It does not load the upstream Python code.

```powershell
cd rust
cargo build --locked
cargo run -- render song.wav out.mp3 nobass 2db compress
cargo run -- render song.wav combined.wav intro opening.wav
cargo run -- render song.wav surround.ogg channels 8
cargo test --locked
# Include localhost authentication test with port 8080 free
cargo test --locked -- --include-ignored
```

Use new output filenames. The renderer refuses to overwrite existing files. The loud effect deliberately clips the signal. Lower playback volume before listening.

## Discord

Enable Message Content Intent in the Discord developer portal. Give the bot View Channel, Send Messages, Attach Files and Manage Roles. Place its role above the role awarded for acceptance and redemption. Configure channel visibility in Discord to restrict audio access. Everyone able to post in the configured channel can run audio commands.

Set these environment variables in the process that launches the bot. The executable does not parse .env files.

| Variable | Value |
| --- | --- |
| DISCORD_BOT_TOKEN | Bot token |
| OWNER_ID | Discord user ID for administration |
| ALLOWED_GUILD_ID | Server ID |
| ALLOWED_CHANNEL_ID | Audio channel ID |
| ACCESS_ROLE_ID | Role granted by key or accepted application |
| ADMIN_TOKEN | Optional private dashboard token of at least 16 characters |

Run `cargo run --locked` from a private writable directory containing the project, or run the built executable from a dedicated data directory. Only run one instance per directory. Protect and back up state.json. It contains keys, application answers, presets, user IDs and aggregate counts. It starts fresh and does not import upstream JSON. In-progress applications and jobs expire on restart.

* Use !help to see commands. Send !convert ogg with an attachment or a Discord attachment URL. For !intro attach the main track first and the intro second. !download accepts YouTube and SoundCloud links.
* !createpreset voice nobass 2db compress saves a private chain. Send !preset voice with an attachment. Use !presets and !presetdelete voice to manage it.
* Send !apply and answer the four questions in DMs. Owners review in DMs using !listapps, !showapp 1 and !decideapp 1 accept or !decideapp 1 reject.
* Owners can DM !genkey 3, !postkeys (up to 40 unused keys), !whois USER_ID and !revoke USER_ID. Members DM !redeem KEY. Role changes and local writes are separate operations. Check Discord roles after a disk error.
* Jobs time out after three minutes. Up to four users can process audio concurrently. Use !cancel to stop your job or application. Inputs are capped at 64 MiB and Discord outputs at 10 MiB. Use !compress for smaller MP3s.

With ADMIN_TOKEN set, open [the dashboard](http://127.0.0.1:8080/) and enter the token. Run `cargo run -- dashboard` for local inspection with the bot stopped. The dashboard shows counters, applications, the latest 200 command events, and active jobs. It supports cancellation. Keep it on loopback.

## Differences from upstream

This is a partial port. The FFmpeg effects, particularly loudv2, approximate the Python DSP. Effects default to MP3. Channel duplication uses Vorbis. The bot uses Discord attachments only and does not send oversized results to external hosts. Status reports job activity. Stats are cumulative. Help and dashboard views are simplified. Application decisions and key management are available through Discord DMs. There is no historical data migration, provider probing, fuzzy help, channel purge, targeted joke command, hidden file embedding, logger bypass, bait generation or ID obfuscation.
