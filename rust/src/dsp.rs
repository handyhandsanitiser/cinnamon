//! Stereo float PCM at 44.1 kHz. Coefficients use the same Butterworth
//! orders and crossover frequencies as Cinnamon's SciPy signal chain.
use anyhow::{Result, ensure};

#[derive(Default, Clone, Copy)]
struct Section {
    z1: f64,
    z2: f64,
}
impl Section {
    fn tick(&mut self, x: f64, [b0, b1, b2, a1, a2]: [f64; 5]) -> f64 {
        let y = b0 * x + self.z1;
        self.z1 = b1 * x - a1 * y + self.z2;
        self.z2 = b2 * x - a2 * y;
        y
    }
}
fn sample(bytes: &[u8]) -> f64 {
    f32::from_le_bytes(bytes.try_into().unwrap()) as f64
}
pub fn process(mut pcm: Vec<u8>) -> Result<Vec<u8>> {
    ensure!(!pcm.is_empty() && pcm.len().is_multiple_of(8));
    let mut state = [[Section::default(); 4]; 2];
    for (i, bytes) in pcm.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let [hp1, hp2, bp1, bp2] = &mut state[i % 2];
        let x = sample(bytes);
        ensure!(x.is_finite());
        let x = hp1.tick(
            x,
            [
                0.9879625153530331,
                -0.9879625153530331,
                0.,
                -0.9879622959982962,
                0.,
            ],
        );
        let x = hp2.tick(x, [1., -2., 1., -1.9878169562522439, 0.9879627347077704]);
        let band = bp1.tick(
            x,
            [
                0.03478603744173828,
                0.06957207488347655,
                0.03478603744173828,
                -1.3634738417784948,
                0.6666003830199239,
            ],
        );
        let band = bp2.tick(band, [1., -2., 1., -1.7450048683017063, 0.8200557749540887]);
        bytes.copy_from_slice(&((x + band * 0.5) as f32).to_le_bytes());
    }
    let frames = (pcm.len() / 8) as f64;
    for (threshold, ratio, drive) in [(0.13, 3.5, 1.15_f64), (0.10, 4.5, 1.08)] {
        let mut energy = [0.0; 2];
        for (i, b) in pcm.as_chunks::<4>().0.iter().enumerate() {
            energy[i % 2] += sample(b).powi(2);
        }
        let gain = energy.map(|e| {
            (threshold / ((e / frames).sqrt() + 1e-9))
                .powf(ratio - 1.)
                .min(1.)
        });
        let scale = drive.tanh();
        for (i, b) in pcm.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let value = (sample(b) * gain[i % 2] * drive).tanh() / scale;
            b.copy_from_slice(&(value as f32).to_le_bytes());
        }
    }
    Ok(pcm)
}

#[test]
fn channels_are_independent() {
    let mut input = vec![0; 8000];
    input[..4].copy_from_slice(&0.1f32.to_le_bytes());
    let result = process(input).unwrap();
    assert!(sample(&result[..4]) > 0.1);
    assert!(
        result
            .as_chunks::<8>()
            .0
            .iter()
            .all(|b| sample(&b[4..]) == 0.)
    );
    assert!(process(vec![0; 7]).is_err());
}
