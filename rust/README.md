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
cargo run -- soundtrack video.mp4 song.wav output.mp4
cargo test --locked
# Include localhost authentication test with port 8080 free
cargo test --locked -- --include-ignored --skip live_synthetic_roundtrip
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

* Use !help to see categories, !help audio processing for a group or !help intro for details. !preview lists audio features. Grant Embed Links for rich menus. Send !convert with an attachment or a Discord attachment URL. It defaults to Ogg and supports WAV, MP3, FLAC, M4A, AAC, WMA and Opus. Simple effects preserve recognized formats. Compression produces MP3 except for Ogg and M4A inputs. The 2db, nobass, intro, compression and channel duplication stages decode to 16-bit PCM with a 128 MiB limit per source. Joined or resampled PCM is limited to 256 MiB. Mixed-rate intros use the higher rate and duplicate mono as needed. For !intro attach the main track first and the intro second. !download accepts YouTube and SoundCloud links.
* !createpreset voice nobass 2db compress saves a private chain. Send !preset voice with an attachment. Use !presets and !presetdelete voice to manage it.
* Send !apply and confirm within two minutes. The first answer is required within five minutes. Later questions allow two, three and three minutes respectively. Timeouts on those questions record a missing answer and the last timeout submits the form. Use !cancel to discard the draft. Owners review in DMs using !listapps, !showapp 1 and !decideapp 1 accept or !decideapp 1 reject.
* Owners can DM !genkey 3, !postkeys (up to 40 unused keys), !whois USER_ID and !revoke USER_ID. Members DM !redeem KEY. Role changes and local writes are separate operations. Check Discord roles after a disk error.
* Jobs time out after three minutes. Up to four users can process audio concurrently. Use !cancel to stop your job or application. Inputs are capped at 64 MiB and Discord outputs at 10 MiB. Use !compress for smaller MP3s.

With ADMIN_TOKEN set, open [the dashboard](http://127.0.0.1:8080/) and enter the token. Run `cargo run -- dashboard` for local inspection with the bot stopped. The dashboard shows counters, applications, the latest 200 command events, and active jobs. It supports cancellation and application review while the bot runs. Keep it on loopback.

## Import from the Python version

Stop both processes and back up the source directory. From a private working directory without an existing state.json, run `cargo run --locked -- import DATA_DIRECTORY` with your own data folder. Do not import the repository's sample records into a live server.

The importer reads applications.json, keys.json, stats.json, history.json and presets.json. It preserves application numbers, answers and decisions, key ownership, command totals, user counts and daily command counts. It skips unsupported presets and reports the number skipped. It retains review metadata, usernames, last command times, and key creation and redemption details when present. It imports per-command error counts and command timestamps to second precision. Timestamps without a UTC offset are interpreted as UTC. Settings and Discord roles are not transferred. Existing state is never merged or overwritten.

## Commands and limits

* Presets are private by default and names are case-insensitive. Use `!createpreset voice nobass --share` in the configured channel to share a chain. Browse with `!presets shared`, run with `!preset @voice` and remove with `!presetdelete @voice`. Only the author can replace a shared chain. The author or bot owner can remove it. Unqualified names prefer private chains. Private listings are delivered by DM. Messages typed in the server are still visible to other members. Each stage produces a file for the next stage. The initial format follows the input. Use `!createpreset voice nobass compress convert flac` to convert after compression or `!createpreset wide nobass createchannels 4` for four-channel Ogg. Lossy stages re-encode the audio. Chains allow up to ten processing stages.
* Use `!stats hour`, `!stats day`, `!stats week`, `!stats month` or `!stats all`. The rolling windows are one hour, 24 hours, seven days and 30 days. Use `!stats graph` for a PNG of the 24 most recent UTC hour buckets including the current partial hour. Upgrading from older Rust state files recovers timestamps only from the last 200 retained logs. Aggregate totals are preserved. Clearing recent activity does not reset statistics.
* `!status` probes the three configured hosts for reachability. A successful response does not guarantee that an upload will succeed.
* For an oversized file, adding `--external` to an audio command allows public uploads to Litterbox, Tmpfiles or Tempfile in order of measured latency. Retries may leave multiple copies. Anyone with the link may access the file. Do not use this flag for private material. Without it, oversized files are rejected.
* loudv2 preserves sample rate and duplicates mono into stereo. Its 85 Hz high pass, vocal band, RMS compression, saturation, gated loudness measurement and final 16-bit conversion run in Rust. Clips shorter than 400 ms skip loudness normalization. Input must exceed 9.6 kHz. The 128 MiB decoded float limit permits roughly three minutes of stereo at 44.1 kHz. The positive 12 LUFS target intentionally clips. Lower playback volume before listening.

## Soundtracks and logging

Use `!soundtrack` with a video followed by an audio attachment. FFmpeg needs libx264 and AAC encoding support. The MP4 contains a single video track and a default audio track labelled Soundtrack. Existing audio is replaced, short tracks are padded and long tracks are trimmed to the video.

The activity logger writes cinnamon.log, errors.log and cinnamon_structured.jsonl under data/logs. Each rotates at 10 MiB with up to ten backups. Set CINNAMON_LOG_LEVEL to DEBUG, INFO (default), WARNING, ERROR or CRITICAL. These files omit arguments, user identities and raw exceptions. State and dashboard activity still include Discord IDs. Clearing dashboard activity does not remove rotated files.

## Read-only verification

Run `cargo run --locked -- check` to check provider homepages and Discord configuration. With all five required environment variables set, it checks bot identity, guild and owner membership, the target channel, permissions and role hierarchy through Discord's HTTP API. It prints missing variable names and does not send messages or change roles. The exit status reflects the Discord check. Inspect the separate provider results for HTTP and connection failures. A successful homepage response does not verify file delivery.

### Optional public file test

Only run this test if you approve publishing a short generated tone to all three services. The test generates an MP3 in an isolated temporary directory, uses randomized upload names and checks the downloaded bytes. It requires all three hosts to succeed. Links and server-side copies may persist according to each service's retention policy. This test never reads tracks from the project.

```powershell
$env:CINNAMON_LIVE_TONE = 'yes'
try {
    cargo test --locked --bin cinnamon providers::live_synthetic_roundtrip -- --ignored --nocapture
} finally {
    Remove-Item Env:CINNAMON_LIVE_TONE
}
```

## Administration

The dashboard binds to loopback. Treat the bearer token as a private administrator credential. In standalone mode it reads and writes the same state as the bot. Never run two instances against one file.

* Keys shows key creation and redemption details. Generate up to 1,000 keys per batch, delete unused keys or save a local backup. Protect the resulting keys-backup-*.json files like state.json. A backup follows the legacy keys.json schema. Use the owner DM command to revoke a redeemed key.
* Controls can clear recent activity or reset statistics. With the bot running, controls also support presence changes, sending a message to the configured channel, DMing unused keys to the owner and stopping the bot after active jobs finish.
* Applications shows reviewer information. A failed role grant leaves an application pending. Failed notification DMs do not undo a completed decision. The reviewer is recorded as dashboard or the owner's Discord ID.
* Local tests exercise startup with old state, key backup and recovery across process restart, mock review retries and concurrent decisions. Run the loopback test only with port 8080 available.

## Differences from upstream

This is a partial port. Help, dashboard controls, logging, key distribution and preset handling differ. Python execution, shell access, arbitrary file operations, Python cog reloading, channel purge, the targeted joke command, hidden file embedding, logger bypass, bait generation and ID obfuscation are omitted. The local suite uses synthetic audio, mock provider responses and loopback HTTP. The optional public file test is separate. Actual Discord delivery and role changes require live verification.
