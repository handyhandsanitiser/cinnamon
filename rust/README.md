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

Use new output filenames. The renderer refuses to overwrite existing files. Both loud and loudv2 deliberately clip the signal. Lower playback volume before listening.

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

Run `cargo run --locked` from a private writable directory containing the project, or run the built executable from a dedicated data directory. Only run one instance per directory. Protect and back up state.json. It contains keys, application answers, presets, user IDs and aggregate counts. It starts fresh unless you explicitly run the importer. In-progress applications and jobs expire on restart.

* Use !help to see commands. Send !convert with an attachment or a Discord attachment URL. It defaults to Ogg and supports WAV, MP3, FLAC, M4A, AAC, WMA and Opus. Simple effects preserve recognized formats. Compression produces MP3 except for Ogg and M4A inputs. The 2db and nobass stages use 16-bit audio with a 128 MiB intermediate limit. For !intro attach the main track first and the intro second. !download accepts YouTube and SoundCloud links.
* !createpreset voice nobass 2db compress saves a private chain. Send !preset voice with an attachment. Use !presets and !presetdelete voice to manage it.
* Send !apply and answer the four questions in DMs. Owners review in DMs using !listapps, !showapp 1 and !decideapp 1 accept or !decideapp 1 reject.
* Owners can DM !genkey 3, !postkeys (up to 40 unused keys), !whois USER_ID and !revoke USER_ID. Members DM !redeem KEY. Role changes and local writes are separate operations. Check Discord roles after a disk error.
* Jobs time out after three minutes. Up to four users can process audio concurrently. Use !cancel to stop your job or application. Inputs are capped at 64 MiB and Discord outputs at 10 MiB. Use !compress for smaller MP3s.

With ADMIN_TOKEN set, open [the dashboard](http://127.0.0.1:8080/) and enter the token. Run `cargo run -- dashboard` for local inspection with the bot stopped. The dashboard shows counters, applications, the latest 200 command events, and active jobs. It supports cancellation and application review while the bot runs. Keep it on loopback.

## Import from the Python version

Stop both processes and back up the source directory. From a private working directory without an existing state.json, run `cargo run --locked -- import DATA_DIRECTORY` with your own data folder. Do not import the repository's sample records into a live server.

The importer reads applications.json, keys.json, stats.json, history.json and presets.json. It preserves application numbers, answers and decisions, key ownership, command totals, user counts and daily command counts. It skips unsupported presets and reports the number skipped. It does not transfer reviewer metadata, error details, original event timestamps, settings or Discord roles. Existing state is never merged or overwritten.

## Commands and limits

* Append `convert ogg` or another supported output format to a preset to select its final format. The default is MP3.
* Use `!stats day`, `!stats week`, `!stats month` or `!stats all`. Windows use UTC calendar days including today, with seven days per week and 30 per month. Imported history retains its recorded date.
* `!status` probes the three configured hosts for reachability. A successful response does not guarantee that an upload will succeed.
* For an oversized file, adding `--external` to an audio command allows public uploads to Litterbox, Tmpfiles or Tempfile in order of measured latency. Retries may leave multiple copies. Anyone with the link may access the file. Do not use this flag for private material. Without it, oversized files are rejected.
* loudv2 uses a 44.1 kHz stereo Butterworth filter chain, two RMS compression and saturation stages, and FFmpeg integrated loudness measurement. It caps intermediate float PCM at 128 MiB, around six minutes. Output may differ from Python due to resampling, metering, rounding and codec behavior.

## Differences from upstream

This is a partial port. Help, dashboard controls, logging, key distribution and preset handling differ. Channel purge, the targeted joke command, hidden file embedding, logger bypass, bait generation and ID obfuscation are omitted. Tests use synthetic audio, mock provider responses and local HTTP. They do not exercise live Discord roles, downloads or uploads.
