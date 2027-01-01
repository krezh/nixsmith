/// How fast it gets there.
const STIFFNESS: f64 = 13.0;

/// A number that moves to another one without going past it. It keeps its speed when the goal
/// changes.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub at: f64,
    speed: f64,
}

impl Spring {
    pub fn resting(at: i32) -> Self {
        Self {
            at: f64::from(at),
            speed: 0.0,
        }
    }

    /// Says whether it is still on its way.
    pub fn advance(&mut self, goal: f64, seconds: f64) -> bool {
        let distance = self.at - goal;
        let pull = self.speed + STIFFNESS * distance;
        let left = (-STIFFNESS * seconds).exp();
        self.at = goal + (distance + pull * seconds) * left;
        self.speed = (self.speed - STIFFNESS * pull * seconds) * left;
        (self.at - goal).abs() > 0.3 || self.speed.abs() > 4.0
    }
}
