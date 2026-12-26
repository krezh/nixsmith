use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};

/// What a condition should say now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewCondition {
    pub type_: &'static str,
    pub status: bool,
    pub reason: &'static str,
    pub message: String,
}

/// Merges new conditions into the existing ones. Returns nothing if they already say the same.
///
/// Conditions of other types stay, and the transition time only changes with the status.
pub fn update_conditions(
    existing: &[Condition],
    new: &[NewCondition],
    generation: Option<i64>,
    now: Time,
) -> Option<Vec<Condition>> {
    let mut updated = existing.to_vec();
    for condition in new {
        let position = updated.iter().position(|c| c.type_ == condition.type_);
        let status = if condition.status { "True" } else { "False" };
        let last_transition_time = position
            .map(|p| &updated[p])
            .filter(|old| old.status == status)
            .map_or_else(|| now.clone(), |old| old.last_transition_time.clone());
        let condition = Condition {
            type_: condition.type_.into(),
            status: status.into(),
            reason: condition.reason.into(),
            message: condition.message.clone(),
            observed_generation: generation,
            last_transition_time,
        };
        match position {
            Some(position) => updated[position] = condition,
            None => updated.push(condition),
        }
    }
    (updated != existing).then_some(updated)
}

#[cfg(test)]
mod tests {
    use k8s_openapi::jiff::Timestamp;

    use super::*;

    fn at(second: i64) -> Time {
        Time(Timestamp::from_second(second).unwrap())
    }

    fn accepted(status: bool) -> NewCondition {
        NewCondition {
            type_: "Accepted",
            status,
            reason: "Reason",
            message: "message".into(),
        }
    }

    #[test]
    fn nothing_changes_when_it_says_the_same() {
        let first = update_conditions(&[], &[accepted(true)], Some(1), at(1)).unwrap();
        assert_eq!(
            update_conditions(&first, &[accepted(true)], Some(1), at(2)),
            None
        );
    }

    #[test]
    fn transition_time_follows_the_status() {
        let first = update_conditions(&[], &[accepted(true)], Some(1), at(1)).unwrap();
        let same = update_conditions(&first, &[accepted(true)], Some(2), at(2)).unwrap();
        assert_eq!(same[0].last_transition_time, at(1));
        assert_eq!(same[0].observed_generation, Some(2));
        let changed = update_conditions(&same, &[accepted(false)], Some(2), at(3)).unwrap();
        assert_eq!(changed[0].last_transition_time, at(3));
    }

    #[test]
    fn other_conditions_stay() {
        let mut other = accepted(true);
        other.type_ = "WebhookReady";
        let first = update_conditions(&[], &[other], None, at(1)).unwrap();
        let both = update_conditions(&first, &[accepted(true)], None, at(2)).unwrap();
        assert_eq!(both.len(), 2);
        assert_eq!(both[0], first[0]);
    }
}
