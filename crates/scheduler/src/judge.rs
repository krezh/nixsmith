use std::time::Duration;

/// A running pod that is silent for this long is lost.
pub const HEARTBEAT_LIMIT: Duration = Duration::from_secs(120);
/// A pod that has not started by then is lost too, since it holds a place that others need.
/// Fetching a large image or adding a node to the cluster takes less.
pub const START_LIMIT: Duration = Duration::from_secs(15 * 60);
const MAX_LOST: u32 = 3;

/// A pod's attempt that has not ended as far as the database knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveAttempt {
    /// Time without a sign of life, since the server's own start at most.
    pub silent: Duration,
    /// How many earlier attempts at the same work were lost.
    pub lost_before: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PodState {
    /// Not started yet, for example because its image is still being fetched.
    Waiting,
    Running,
    OutOfMemory,
    TimedOut,
    Ended,
}

/// What to do about an attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Continue,
    /// Try again with a new pod.
    Retry(String),
    OutOfMemory,
    /// What was running is to blame, and would do the same again.
    LimitReached(String),
    /// Too many pods were lost.
    GiveUp(String),
}

/// Trying again helps if the pod or its node disappeared, but not if a limit was too low.
pub fn judge(attempt: &ActiveAttempt, pod: Option<PodState>) -> Verdict {
    let problem = match pod {
        Some(PodState::OutOfMemory) => return Verdict::OutOfMemory,
        Some(PodState::TimedOut) => return Verdict::LimitReached("timed out".into()),
        Some(PodState::Waiting) if attempt.silent < START_LIMIT => return Verdict::Continue,
        Some(PodState::Waiting) => "the pod did not start within 15 minutes",
        Some(PodState::Running) if attempt.silent < HEARTBEAT_LIMIT => return Verdict::Continue,
        Some(PodState::Running) => "the pod stopped answering",
        Some(PodState::Ended) => "the pod ended early",
        None => "the pod disappeared",
    };
    judge_lost(attempt, problem)
}

/// The same for a pod that is certainly lost.
pub fn judge_lost(attempt: &ActiveAttempt, problem: &str) -> Verdict {
    if attempt.lost_before + 1 >= MAX_LOST {
        Verdict::GiveUp(format!("{problem} ({MAX_LOST} pods were lost)"))
    } else {
        Verdict::Retry(problem.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attempt(silent: u64, lost_before: u32) -> ActiveAttempt {
        ActiveAttempt {
            silent: Duration::from_secs(silent),
            lost_before,
        }
    }

    #[test]
    fn a_pod_that_answers_goes_on() {
        for (silent, pod) in [(119, PodState::Running), (899, PodState::Waiting)] {
            assert_eq!(judge(&attempt(silent, 2), Some(pod)), Verdict::Continue);
        }
    }

    #[test]
    fn a_lost_pod_is_replaced_twice() {
        for (silent, pod) in [
            (120, Some(PodState::Running)),
            (900, Some(PodState::Waiting)),
            (0, Some(PodState::Ended)),
            (0, None),
        ] {
            let verdict = |lost| judge(&attempt(silent, lost), pod);
            assert!(matches!(verdict(0), Verdict::Retry(_)));
            assert!(matches!(verdict(1), Verdict::Retry(_)));
            assert!(matches!(verdict(2), Verdict::GiveUp(_)));
        }
    }

    #[test]
    fn a_limit_that_was_reached_is_not_tried_again() {
        let verdict = |pod| judge(&attempt(0, 0), Some(pod));
        assert!(matches!(
            verdict(PodState::TimedOut),
            Verdict::LimitReached(_)
        ));
        assert_eq!(verdict(PodState::OutOfMemory), Verdict::OutOfMemory);
    }
}
