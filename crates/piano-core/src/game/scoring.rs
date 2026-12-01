//! Timing windows, grades, points and stars.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Grade {
    Perfect,
    Great,
    Good,
    /// Untimed modes: the right note, whenever it was played.
    Correct,
}

impl Grade {
    pub fn label(self) -> &'static str {
        match self {
            Grade::Perfect => "Perfect",
            Grade::Great => "Great",
            Grade::Good => "Good",
            Grade::Correct => "Correct",
        }
    }

    pub fn points(self) -> u32 {
        match self {
            Grade::Perfect => 100,
            Grade::Great => 70,
            Grade::Good => 40,
            Grade::Correct => 60,
        }
    }

    /// Contribution to accuracy (0..1).
    pub fn weight(self) -> f64 {
        match self {
            Grade::Perfect | Grade::Correct => 1.0,
            Grade::Great => 0.8,
            Grade::Good => 0.55,
        }
    }
}

/// Timing windows in real seconds (independent of the practice tempo).
pub const PERFECT_WINDOW: f64 = 0.070;
pub const GREAT_WINDOW: f64 = 0.130;
pub const GOOD_WINDOW: f64 = 0.220;

pub fn grade_for_offset(offset_real_secs: f64) -> Option<Grade> {
    let a = offset_real_secs.abs();
    if a <= PERFECT_WINDOW {
        Some(Grade::Perfect)
    } else if a <= GREAT_WINDOW {
        Some(Grade::Great)
    } else if a <= GOOD_WINDOW {
        Some(Grade::Good)
    } else {
        None
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScoreCard {
    pub points: u64,
    pub combo: u32,
    pub max_combo: u32,
    pub perfect: u32,
    pub great: u32,
    pub good: u32,
    pub correct: u32,
    pub missed: u32,
    pub wrong: u32,
    pub total_notes: u32,
    weight_sum: f64,
}

impl ScoreCard {
    pub fn new(total_notes: usize) -> Self {
        ScoreCard {
            total_notes: total_notes as u32,
            ..Default::default()
        }
    }

    pub fn multiplier(&self) -> u32 {
        1 + (self.combo / 10).min(3)
    }

    pub fn hit(&mut self, g: Grade) {
        self.combo += 1;
        self.max_combo = self.max_combo.max(self.combo);
        self.points += (g.points() * self.multiplier()) as u64;
        self.weight_sum += g.weight();
        match g {
            Grade::Perfect => self.perfect += 1,
            Grade::Great => self.great += 1,
            Grade::Good => self.good += 1,
            Grade::Correct => self.correct += 1,
        }
    }

    pub fn miss(&mut self) {
        self.combo = 0;
        self.missed += 1;
    }

    pub fn wrong(&mut self) {
        self.combo = 0;
        self.wrong += 1;
    }

    pub fn judged(&self) -> u32 {
        self.perfect + self.great + self.good + self.correct + self.missed
    }

    /// Accuracy in percent. Wrong notes cost a little even when the right
    /// note followed.
    pub fn accuracy(&self) -> f64 {
        let n = self.judged().max(1) as f64;
        let penalty = self.wrong as f64 * 0.25;
        (100.0 * (self.weight_sum - penalty).max(0.0) / n).clamp(0.0, 100.0)
    }

    pub fn stars(&self) -> u8 {
        let a = self.accuracy();
        if self.judged() == 0 {
            0
        } else if a >= 95.0 {
            3
        } else if a >= 80.0 {
            2
        } else if a >= 60.0 {
            1
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows() {
        assert_eq!(grade_for_offset(0.0), Some(Grade::Perfect));
        assert_eq!(grade_for_offset(-0.1), Some(Grade::Great));
        assert_eq!(grade_for_offset(0.2), Some(Grade::Good));
        assert_eq!(grade_for_offset(0.3), None);
    }

    #[test]
    fn combo_and_stars() {
        let mut s = ScoreCard::new(20);
        for _ in 0..19 {
            s.hit(Grade::Perfect);
        }
        s.miss();
        assert_eq!(s.max_combo, 19);
        assert_eq!(s.combo, 0);
        assert!((s.accuracy() - 95.0).abs() < 1e-9);
        assert_eq!(s.stars(), 3);
        s.wrong();
        assert_eq!(s.stars(), 2);
    }
}
