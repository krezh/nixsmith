use super::*;

async fn sent(log: &LogBuffer) -> Vec<LogPart> {
    let parts = RefCell::new(Vec::new());
    let send = async |part| {
        parts.borrow_mut().push(part);
        Ok(())
    };
    log.send(send).await.unwrap();
    parts.into_inner()
}

#[tokio::test]
async fn a_closed_log_is_sent_at_once() {
    let log = LogBuffer::new(None, 1024);
    log.add("\u{1b}[1mone\u{1b}[0m\n");
    log.add("two");
    log.close();
    let parts = tokio::time::timeout(COLLECT / 2, sent(&log)).await.unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!((parts[0].start, parts[0].text.as_str()), (0, "one\ntwo\n"));
}

#[tokio::test]
async fn long_logs_arrive_in_parts_that_follow_one_another() {
    let log = LogBuffer::new(None, u64::MAX);
    let line = "ä".repeat(1000);
    for _ in 0..300 {
        log.add(&line);
    }
    log.close();
    let parts = sent(&log).await;
    assert_eq!(parts.len(), 3);
    let mut next = 0;
    for part in &parts {
        assert!(part.start == next && part.text.len() <= LogPart::MAX);
        next += part.text.len() as u64;
    }
    assert_eq!(next, 300 * 2001);
}

#[test]
fn a_long_log_is_not_copied_for_each_part() {
    let log = LogBuffer::new(None, u64::MAX);
    let parts = 64;
    log.add(&"x".repeat(parts * LogPart::MAX - 1));
    let place = || log.state.borrow().text.as_ptr();
    let (mut before, mut moves, mut next) = (place(), 0, 0);
    while let Some(part) = log.take() {
        assert_eq!(part.start, next);
        next += part.text.len() as u64;
        moves += usize::from(place() != before);
        before = place();
    }
    assert_eq!(next as usize, parts * LogPart::MAX);
    assert!(moves < 10, "moved {moves} times for {parts} parts");
}

#[tokio::test]
async fn a_log_ends_at_its_limit_with_a_note() {
    let log = LogBuffer::new(None, 10);
    for line in ["12345", "1234567", "1"] {
        log.add(line);
    }
    log.close();
    let parts = sent(&log).await;
    assert!(
        parts[0]
            .text
            .starts_with("12345\n[The log was cut off here")
    );
    assert_eq!(parts[0].text.lines().count(), 2);
}
