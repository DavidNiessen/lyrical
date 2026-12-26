//! Tempo changes used to rehearse the recognizer against known answers.

/// Changes tempo and keeps the pitch, like the key lock on a deck (WSOLA).
pub fn stretch(input: &[f32], rate: u32, tempo: f64) -> Vec<f32> {
    let window = (rate as f64 * 0.060) as usize & !1;
    let hop = window / 2;
    let search = (rate as f64 * 0.012) as isize;
    if (tempo - 1.0).abs() < 1e-6 || input.len() < window * 4 {
        return input.to_vec();
    }
    let shape: Vec<f32> = (0..window)
        .map(|i| {
            let phase = std::f32::consts::TAU * i as f32 / window as f32;
            0.5 - 0.5 * phase.cos()
        })
        .collect();
    let blocks = ((input.len() - window * 2) as f64 / (hop as f64 * tempo)) as usize;
    let mut out = vec![0.0; blocks * hop + window];
    let mut previous = 0usize;
    for block in 0..blocks {
        let ideal = (block as f64 * hop as f64 * tempo) as isize;
        let start = if block == 0 {
            0
        } else {
            // Continue where the last block would have gone next.
            let target = &input[previous + hop..previous + hop + hop];
            let mut best = (f32::MIN, ideal);
            for shift in (-search..=search).step_by(2) {
                let at = ideal + shift;
                if at < 0 || at as usize + window >= input.len() {
                    continue;
                }
                let candidate = &input[at as usize..at as usize + hop];
                let (mut dot, mut energy) = (0.0f32, 1e-9f32);
                for (a, b) in target.iter().zip(candidate).step_by(4) {
                    dot += a * b;
                    energy += b * b;
                }
                let score = dot / energy.sqrt();
                if score > best.0 {
                    best = (score, at);
                }
            }
            best.1.max(0) as usize
        };
        let start = start.min(input.len() - window * 2);
        for i in 0..window {
            out[block * hop + i] += input[start + i] * shape[i];
        }
        previous = start;
    }
    out
}

/// Changes tempo and pitch together, like a deck without key lock.
pub fn varispeed(input: &[f32], tempo: f64) -> Vec<f32> {
    super::resample::resample(input, (1_000_000.0 * tempo) as u32, 1_000_000)
}
