use nixsmith_core::EventBatch;
use serde::Serialize;

/// The server takes requests of up to 2 MiB.
const BATCH_BYTES: usize = 1024 * 1024;

/// Divides events, of which the first has this number, into parts that the server accepts.
pub(crate) fn batches<E: Serialize>(
    first: u64,
    events: Vec<E>,
) -> Result<Vec<EventBatch<E>>, serde_json::Error> {
    let mut batches: Vec<EventBatch<E>> = Vec::new();
    let mut size = 0;
    for (number, event) in (first..).zip(events) {
        let bytes = serde_json::to_vec(&event)?.len() + 1;
        match batches.last_mut() {
            Some(batch) if size + bytes <= BATCH_BYTES => {
                size += bytes;
                batch.events.push(event);
            }
            _ => {
                size = bytes;
                batches.push(EventBatch {
                    first: number,
                    events: vec![event],
                });
            }
        }
    }
    Ok(batches)
}

#[cfg(test)]
mod tests {
    use nixsmith_core::WorkerEvent;

    use super::*;

    #[test]
    fn a_large_evaluation_is_sent_in_parts() {
        // Quotes take twice the space in JSON.
        let events: Vec<WorkerEvent> = (0..200)
            .map(|number| WorkerEvent::OutputFailed {
                attribute: format!("checks.x86_64-linux.test-{number}"),
                reason: "\"".repeat(32 * 1024),
            })
            .collect();
        let batches = batches(2, events.clone()).unwrap();
        assert!(batches.len() > 10);
        let mut next = 2;
        for batch in &batches {
            assert_eq!(batch.first, next);
            assert!(serde_json::to_vec(batch).unwrap().len() < BATCH_BYTES + 1024);
            next += batch.events.len() as u64;
        }
        let sent: Vec<WorkerEvent> = batches.into_iter().flat_map(|batch| batch.events).collect();
        assert_eq!(sent, events);
    }

    #[test]
    fn few_events_are_sent_at_once() {
        let events = vec![WorkerEvent::Finished { error: None }; 3];
        assert_eq!(
            batches(5, events.clone()).unwrap(),
            [EventBatch { first: 5, events }]
        );
        assert!(batches::<WorkerEvent>(1, vec![]).unwrap().is_empty());
    }
}
