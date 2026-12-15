use serde_json::json;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone, Copy, PartialOrd, PartialEq)]
pub enum Level {
    Debug,
    Info,
    Warning,
    Error,
    Critical,
}
impl Level {
    fn label(self) -> &'static str {
        match self {
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warning => "WARNING",
            Self::Error => "ERROR",
            Self::Critical => "CRITICAL",
        }
    }
    fn configured() -> Self {
        match std::env::var("CINNAMON_LOG_LEVEL")
            .unwrap_or_default()
            .to_ascii_uppercase()
            .as_str()
        {
            "DEBUG" => Self::Debug,
            "WARNING" => Self::Warning,
            "ERROR" => Self::Error,
            "CRITICAL" => Self::Critical,
            _ => Self::Info,
        }
    }
}

pub struct Logger {
    dir: PathBuf,
    limit: u64,
    keep: usize,
    level: Level,
}
static WRITER: Mutex<()> = Mutex::new(());
impl Logger {
    pub fn new(root: &Path) -> Self {
        Self {
            dir: root.join("data/logs"),
            limit: 10 * 1024 * 1024,
            keep: 10,
            level: Level::configured(),
        }
    }
    fn append(&self, name: &str, line: &str) -> io::Result<()> {
        let path = self.dir.join(name);
        let len = match fs::metadata(&path) {
            Ok(m) => m.len(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
            Err(e) => return Err(e),
        };
        if len > 0 && len + line.len() as u64 + 1 > self.limit {
            for i in (1..=self.keep).rev() {
                let from = if i == 1 {
                    path.clone()
                } else {
                    self.dir.join(format!("{name}.{}", i - 1))
                };
                if from.try_exists()? {
                    fs::rename(from, self.dir.join(format!("{name}.{i}")))?;
                }
            }
        }
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(file, "{line}")
    }
    // Event labels come from the program. Never serialize command arguments,
    // message contents, Discord identities, URLs, or raw process errors.
    pub fn event(&self, level: Level, message: &'static str, command: Option<&str>) {
        if let Err(e) = self.write(level, message, command) {
            eprintln!("Log write failed ({:?})", e.kind());
        }
    }
    fn write(&self, level: Level, message: &'static str, command: Option<&str>) -> io::Result<()> {
        if level < self.level {
            return Ok(());
        }
        let _guard = WRITER.lock().unwrap_or_else(|e| e.into_inner());
        fs::create_dir_all(&self.dir)?;
        let command =
            command.filter(|v| v.len() <= 32 && v.bytes().all(|c| c.is_ascii_alphanumeric()));
        let now = crate::state::timestamp();
        let line = format!(
            "{now} [{}] {message} {}",
            level.label(),
            command.unwrap_or("")
        );
        self.append("cinnamon.log", line.trim_end())?;
        if level >= Level::Error {
            self.append("errors.log", line.trim_end())?;
        }
        let record = json!({"timestamp":now,"level":level.label(),"logger":"cinnamon","message":message,"context":{"command":command}});
        self.append("cinnamon_structured.jsonl", &record.to_string())
    }
}

#[test]
fn rotation_and_redaction() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let mut logger = Logger::new(temp.path());
    logger.limit = 1;
    logger.keep = 2;
    logger.level = Level::Info;
    logger.write(Level::Debug, "ignored", None)?;
    assert!(!logger.dir.exists());
    for _ in 0..5 {
        logger.write(Level::Info, "Command", Some("convert"))?;
    }
    logger.write(Level::Error, "Failed", Some("redeem private-value"))?;
    assert!(logger.dir.join("cinnamon.log.2").exists());
    assert!(!logger.dir.join("cinnamon.log.3").exists());
    let errors = fs::read_to_string(logger.dir.join("errors.log"))?;
    assert!(errors.contains("Failed") && !errors.contains("private-value"));
    let record: serde_json::Value =
        serde_json::from_slice(&fs::read(logger.dir.join("cinnamon_structured.jsonl"))?)?;
    assert_eq!(record["level"], "ERROR");
    assert!(record["context"]["command"].is_null());
    Ok(())
}
