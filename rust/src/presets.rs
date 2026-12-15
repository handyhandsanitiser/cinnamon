use crate::{audio, state::Data};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct SharedPreset {
    pub owner: u64,
    pub steps: Vec<String>,
}

impl Data {
    pub fn find_preset(&self, user: u64, query: &str) -> Option<Vec<String>> {
        let key = query.to_lowercase();
        let private = self.presets.get(&user).and_then(|p| {
            p.iter()
                .find(|(k, _)| k.to_lowercase() == key)
                .map(|(_, v)| v.clone())
        });
        private.or_else(|| {
            self.shared_presets
                .get(key.trim_start_matches('@'))
                .map(|p| p.steps.clone())
        })
    }
    pub fn edit_preset(
        &mut self,
        user: u64,
        owner: u64,
        delete: bool,
        args: &[&str],
    ) -> Result<String> {
        let first = args.first().context("Name required")?;
        let name = first.trim_start_matches('@').to_lowercase();
        ensure!(
            !name.is_empty()
                && name.len() <= 32
                && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        );
        let shared = first.starts_with('@') || args.contains(&"--share");
        let steps: Vec<_> = args[1..]
            .iter()
            .copied()
            .filter(|s| *s != "--share")
            .collect();
        if !delete {
            audio::preset(&steps, "mp3")?;
        }
        let normalized = steps
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect::<Vec<String>>();
        if shared {
            if let Some(old) = self.shared_presets.get(&name) {
                ensure!(
                    old.owner == user || (delete && owner == user),
                    "Only the author can replace a shared preset"
                );
            }
            if delete {
                self.shared_presets
                    .remove(&name)
                    .context("Shared preset missing")?;
                return Ok("Shared preset deleted.".into());
            }
            self.shared_presets.insert(
                name.clone(),
                SharedPreset {
                    owner: user,
                    steps: normalized,
                },
            );
            return Ok(format!(
                "Shared preset saved. Run !preset @{name} with an attachment."
            ));
        }
        let p = self.presets.entry(user).or_default();
        let existing = p.keys().find(|k| k.to_lowercase() == name).cloned();
        if let Some(old) = existing {
            p.remove(&old);
        } else {
            ensure!(!delete, "Use @name to delete a shared preset");
        }
        if delete {
            return Ok("Private preset deleted.".into());
        }
        p.insert(name, normalized);
        Ok("Private preset saved.".into())
    }
    pub fn preset_pages(&self, user: u64, shared: bool) -> Vec<String> {
        let mut pages = vec![if shared {
            "**Shared presets**".to_string()
        } else {
            "**Your presets**".to_string()
        }];
        let lines: Vec<String> = if shared {
            self.shared_presets
                .iter()
                .map(|(k, p)| format!("@{k} · {} steps · {}", p.steps.len(), p.steps.join(" ")))
                .collect()
        } else {
            self.presets
                .get(&user)
                .into_iter()
                .flatten()
                .map(|(k, v)| format!("{k} · {}", v.join(" ")))
                .collect()
        };
        if lines.is_empty() {
            pages[0].push_str("\nNo presets saved.")
        }
        for line in lines {
            let line: String = line.chars().take(400).collect();
            if pages.last().unwrap().len() + line.len() + 1 > 1800 {
                pages.push(String::new());
            }
            let current = pages.last_mut().unwrap();
            current.push('\n');
            current.push_str(&line);
        }
        pages
    }
}

#[test]
fn sharing_requires_opt_in_and_enforces_ownership() -> Result<()> {
    let mut d = Data::default();
    d.edit_preset(1, 9, false, &["Bass", "2db"])?;
    assert!(d.find_preset(2, "bass").is_none());
    d.edit_preset(2, 9, false, &["Bass", "nobass", "--share"])?;
    assert_eq!(d.find_preset(1, "bass").unwrap(), ["2db"]);
    assert_eq!(d.find_preset(1, "@BASS").unwrap(), ["nobass"]);
    assert_eq!(d.find_preset(3, "bass").unwrap(), ["nobass"]);
    assert!(d.edit_preset(3, 9, false, &["@bass", "loud"]).is_err());
    assert!(d.edit_preset(3, 9, true, &["@bass"]).is_err());
    let mut restored: Data = serde_json::from_slice(&serde_json::to_vec(&d)?)?;
    restored.edit_preset(9, 9, true, &["@bass"])?;
    assert!(restored.find_preset(3, "bass").is_none());
    assert_eq!(restored.find_preset(1, "bass").unwrap(), ["2db"]);
    Ok(())
}
