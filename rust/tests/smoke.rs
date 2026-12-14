use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::Command;
use std::time::Duration;
const BIN: &str = env!("CARGO_BIN_EXE_cinnamon");

#[test]
fn audio_outputs() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    assert!(
        Command::new("ffmpeg")
            .current_dir(dir)
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=d=1", "test.wav"])
            .status()
            .unwrap()
            .success()
    );
    for (name, opts, expected) in [
        ("joined.wav", vec!["intro", "test.wav"], "duration=2.000000"),
        ("multi.ogg", vec!["channels", "32"], "channels=32"),
        (
            "chain.mp3",
            vec!["nobass", "2db", "compress"],
            "codec_name=mp3",
        ),
        ("norm.flac", vec!["normalize"], "codec_name=flac"),
        ("v2.m4a", vec!["loudv2"], "codec_name=aac"),
        ("clip.wav", vec!["loud"], "channels=2"),
        ("converted.wma", vec![], "codec_name=wmav2"),
    ] {
        let result = Command::new(BIN)
            .current_dir(dir)
            .args(["render", "test.wav", name])
            .args(opts)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let probe = Command::new("ffprobe")
            .current_dir(dir)
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=duration,channels,codec_name",
                name,
            ])
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&probe.stdout).contains(expected),
            "{probe:?}"
        );
    }
    for n in ["0", "33"] {
        assert!(
            !Command::new(BIN)
                .current_dir(dir)
                .args(["render", "test.wav", "bad.ogg", "channels", n])
                .output()
                .unwrap()
                .status
                .success()
        );
    }
}

#[test]
#[ignore = "requires free loopback port 8080"]
fn dashboard_auth() {
    let tmp = tempfile::tempdir().unwrap();
    let mut child = Command::new(BIN)
        .current_dir(tmp.path())
        .env("ADMIN_TOKEN", "test-only-local-token")
        .arg("dashboard")
        .spawn()
        .unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        std::thread::sleep(Duration::from_secs(1));
        assert!(child.try_wait().unwrap().is_none());
        for (method, path, key, status) in [
            ("GET", "stats", "wrong", "401"),
            ("GET", "stats", "test-only-local-token", "200"),
            ("GET", "daily", "test-only-local-token", "200"),
            ("GET", "applications", "wrong", "401"),
            ("POST", "review/1/accept", "wrong", "401"),
            ("POST", "review/1/accept", "test-only-local-token", "400"),
            ("POST", "cancel/5", "wrong", "401"),
            ("GET", "unknown", "test-only-local-token", "404"),
        ] {
            let mut stream = TcpStream::connect("127.0.0.1:8080").unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            write!(stream,"{method} /api/{path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {key}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            let mut buf = String::new();
            stream.read_to_string(&mut buf).unwrap();
            assert!(buf.starts_with(&format!("HTTP/1.1 {status}")), "{buf}");
        }
    }));
    let _ = child.kill();
    let _ = child.wait();
    result.unwrap();
}

// Reference PCM captured from Cinnamon 60d3f50 with pydub 0.25.1.
// Compare the decoded samples, because RIFF metadata varies by encoder.
#[test]
fn python_reference_pcm() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for (rate, ch, expected) in [
        (
            44100,
            1,
            [
                0x5f873090ed60686fu64,
                0x97d999d7190ec158,
                0x8c7e38617b17cf27,
                0xaa373d931cdc566d,
            ],
        ),
        (
            48000,
            2,
            [
                0x45ed43c5b5eb064e,
                0x79bb557820f8e2a3,
                0x162e3e5adc718ae3,
                0xe9aeb1ff563cf2a3,
            ],
        ),
    ] {
        let raw: Vec<u8> = (0..rate / 10)
            .flat_map(|i| {
                (0..ch).flat_map(move |j| {
                    (((i * 719 + j * 11111) % 60001 - 30000) as i16).to_le_bytes()
                })
            })
            .collect();
        std::fs::write(dir.join("input.raw"), raw).unwrap();
        assert!(
            Command::new("ffmpeg")
                .current_dir(dir)
                .args([
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "s16le",
                    "-ar",
                    &rate.to_string(),
                    "-ac",
                    &ch.to_string(),
                    "-i",
                    "input.raw",
                    "input.wav"
                ])
                .status()
                .unwrap()
                .success()
        );
        for (effect, reference) in ["2db", "nobass", "convert", "loud"]
            .into_iter()
            .zip(expected)
        {
            let name = format!("{rate}-{effect}.wav");
            let mut cmd = Command::new(BIN);
            cmd.current_dir(dir).args(["render", "input.wav", &name]);
            if effect != "convert" {
                cmd.arg(effect);
            }
            assert!(cmd.output().unwrap().status.success());
            let decoded = Command::new("ffmpeg")
                .current_dir(dir)
                .args(["-v", "error", "-i", &name, "-f", "s16le", "-"])
                .output()
                .unwrap();
            assert!(decoded.status.success());
            let channels = if effect == "loud" { 2 } else { ch };
            assert_eq!(decoded.stdout.len(), (rate / 10 * channels * 2) as usize);
            let hash = decoded.stdout.iter().fold(14695981039346656037u64, |h, b| {
                (h ^ u64::from(*b)).wrapping_mul(1099511628211)
            });
            assert_eq!(hash, reference, "{rate} {effect}");
        }
    }
}
