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
