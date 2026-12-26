use super::*;

#[test]
fn a_file_is_deleted_when_it_is_a_week_old() {
    let written = UNIX_EPOCH + 100 * DAY;
    let files = [FoundFile { id: (), written }];
    let day = |time: f64| time / DAY.as_secs_f64();
    for age in [UPLOAD_AGE, BUNDLE_AGE] {
        let deleted = started(&files, age)[0] + age.as_secs_f64();
        assert!((day(deleted) - 107.0).abs() < 0.001);
    }
}
