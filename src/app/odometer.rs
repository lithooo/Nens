use super::*;

#[derive(Debug, Clone)]
pub struct OdometerDigitAnim {
    pub prev_ch: char,
    pub next_ch: char,
    pub progress: f32,
    pub dir: f32,
}

#[derive(Debug, Clone)]
pub struct OdometerStringState {
    pub current: String,
    pub digits: Vec<OdometerDigitAnim>,
    pub last_used_ms: u64,
}

fn parse_digits_u64(s: &str) -> Option<u64> {
    let mut acc: u64 = 0;
    let mut any = false;
    for ch in s.chars() {
        if let Some(d) = ch.to_digit(10) {
            acc = acc.saturating_mul(10).saturating_add(d as u64);
            any = true;
        }
    }
    if any { Some(acc) } else { None }
}

pub fn diff_odometer_chars(prev: &str, next: &str, reduced_motion: bool) -> Vec<OdometerDigitAnim> {
    let prev_chars: Vec<char> = prev.chars().collect();
    let next_chars: Vec<char> = next.chars().collect();
    let dir = match (parse_digits_u64(prev), parse_digits_u64(next)) {
        (Some(p), Some(n)) if n < p => -1.0_f32,
        _ => 1.0_f32,
    };
    let n_len = next_chars.len();
    let p_len = prev_chars.len();
    let mut out = Vec::with_capacity(n_len);
    for idx in 0..n_len {
        let rev_i = n_len - 1 - idx;
        let next_ch = next_chars[idx];
        let prev_ch = if rev_i < p_len {
            prev_chars[p_len - 1 - rev_i]
        } else {
            ' '
        };
        let progress = if reduced_motion || prev_ch == next_ch {
            1.0
        } else {
            0.0
        };
        out.push(OdometerDigitAnim {
            prev_ch,
            next_ch,
            progress,
            dir,
        });
    }
    out
}

impl AppState {
    pub fn update_odometer(&mut self, key: u64, next: &str, now_ms: u64) {
        let reduced = self.config.motion_preset == MotionPreset::ReducedMotion;
        match self.odometers.get_mut(&key) {
            Some(st) => {
                st.last_used_ms = now_ms;
                if st.current != next {
                    st.digits = diff_odometer_chars(&st.current, next, reduced);
                    st.current.clear();
                    st.current.push_str(next);
                }
            }
            None => {
                let digits = next
                    .chars()
                    .map(|ch| OdometerDigitAnim {
                        prev_ch: ch,
                        next_ch: ch,
                        progress: 1.0,
                        dir: 1.0,
                    })
                    .collect();
                self.odometers.insert(
                    key,
                    OdometerStringState {
                        current: next.to_string(),
                        digits,
                        last_used_ms: now_ms,
                    },
                );
            }
        }
    }

    pub fn has_active_odometer(&self) -> bool {
        self.odometers
            .values()
            .any(|s| s.digits.iter().any(|d| d.progress < 0.999))
    }
}
