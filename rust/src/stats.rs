use crate::state::Data;
use anyhow::{Result, bail};
use std::collections::BTreeMap;

pub struct Report {
    pub text: String,
    bins: [u64; 24],
    start: i64,
}
impl Data {
    pub fn report(&self, period: &str, now: i64) -> Result<Report> {
        let (label, width) = match period {
            "hour" => ("Last hour", 3600),
            "day" => ("Last 24 hours", 86400),
            "week" => ("Last 7 days", 7 * 86400),
            "month" => ("Last 30 days", 30 * 86400),
            "graph" => ("Hourly activity · UTC", 86400),
            "" | "all" => ("All time", 0),
            _ => bail!("Unknown timeframe"),
        };
        let start = now.div_euclid(3600) - 23;
        let mut bins = [0; 24];
        let mut counts = BTreeMap::new();
        for (at, cmd) in &self.history {
            if *at > now {
                continue;
            }
            let hour = at.div_euclid(3600);
            if hour >= start {
                bins[(hour - start) as usize] += 1;
            }
            if width != 0
                && (if period == "graph" {
                    hour >= start
                } else {
                    *at >= now - width
                })
            {
                *counts.entry(cmd.clone()).or_insert(0u64) += 1;
            }
        }
        if width == 0 {
            counts = self.counts.clone();
        }
        let total = counts.values().sum::<u64>();
        let mut entries: Vec<_> = counts.into_iter().collect();
        entries.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let mut text = format!("**{label}** · {total} commands");
        if width == 0 {
            text.push_str(&format!(
                " · {} users · {} errors",
                self.users.len(),
                self.errors.values().sum::<u64>()
            ));
        }
        if period == "graph" {
            let peak = bins.iter().max().copied().unwrap_or_default();
            let peak_hour = bins.iter().position(|n| *n == peak).unwrap_or(0);
            text.push_str(&format!(
                "\nCommands per hour · peak {peak} at {:02}:00 · current hour partial",
                (start + peak_hour as i64).rem_euclid(24)
            ));
        }
        for (name, n) in entries.into_iter().take(10) {
            text.push_str(&format!("\n!{name}  {n}"));
        }
        Ok(Report { text, bins, start })
    }
}

// Integer labels keep the graph independent of system fonts and GUI libraries.
const WIDTH: usize = 960;
const HEIGHT: usize = 364;
struct Canvas(Vec<u8>);
impl Canvas {
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, color: [u8; 3]) {
        for row in y..(y + h).min(HEIGHT) {
            for col in x..(x + w).min(WIDTH) {
                let i = (row * WIDTH + col) * 3;
                self.0[i..i + 3].copy_from_slice(&color);
            }
        }
    }
    fn label(&mut self, x: usize, y: usize, s: &str) {
        let glyphs = [
            0b111101101101111u16,
            0b010110010010111,
            0b111001111100111,
            0b111001111001111,
            0b101101111001001,
            0b111100111001111,
            0b111100111101111,
            0b111001010010010,
            0b111101111101111,
            0b111101111001111,
        ];
        for (j, b) in s.bytes().enumerate() {
            let bits = glyphs[(b - b'0') as usize];
            for i in 0..15 {
                if bits & (1 << (14 - i)) != 0 {
                    self.rect(x + j * 12 + i % 3 * 3, y + i / 3 * 3, 3, 3, [238, 235, 248]);
                }
            }
        }
    }
}

impl Report {
    pub fn chart(&self) -> Result<Vec<u8>> {
        let mut canvas = Canvas(vec![0; WIDTH * HEIGHT * 3]);
        canvas.rect(0, 0, WIDTH, HEIGHT, [31, 32, 39]);
        let max = self.bins.iter().max().copied().unwrap_or(0).max(1);
        let unit = max.div_ceil(4);
        for n in 0..=4 {
            let y = 310 - n * 70;
            let label = (n as u64 * unit).to_string();
            canvas.label(75usize.saturating_sub(label.len() * 12), y - 7, &label);
            canvas.rect(84, y, 856, 1, [73, 74, 90]);
        }
        for (i, n) in self.bins.iter().enumerate() {
            let x = 92 + i * 35;
            let h = (n * 70 / unit) as usize;
            let color = if *n == max {
                [255, 183, 121]
            } else {
                [136, 146, 255]
            };
            canvas.rect(x, 310 - h, 25, h, color);
            canvas.label(
                x + 2,
                327,
                &format!("{:02}", (self.start + i as i64).rem_euclid(24)),
            );
        }
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, WIDTH as u32, HEIGHT as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header()?.write_image_data(&canvas.0)?;
        Ok(bytes)
    }
}

#[test]
fn rolling_windows_and_graph() {
    let now = 1_800_000_001;
    let mut d = Data::default();
    for age in [-1, 0, 3600, 3601, 86400, 86401, 604800, 604801] {
        d.history.push((now - age, "convert".into()));
    }
    for (period, total) in [("hour", 2), ("day", 4), ("week", 6)] {
        assert!(
            d.report(period, now)
                .unwrap()
                .text
                .contains(&format!("{total} commands"))
        );
    }
    let r = d.report("graph", now).unwrap();
    assert_eq!(r.bins[23], 1);
    assert_eq!(r.bins[22], 2);
    let image = r.chart().unwrap();
    assert!(image.starts_with(b"\x89PNG\r\n\x1a\n"));
}
