use super::*;

#[test]
fn values_are_written_as_prometheus_expects() {
    let mut text = MetricsText::default();
    text.describe("pods", "gauge", "Pods that run.");
    text.value("pods", &[], 3);
    text.value("pods", &[("a", "\\ \" \n"), ("b", "ö")], 0.5);
    let expected = concat!(
        "# HELP pods Pods that run.\n",
        "# TYPE pods gauge\n",
        "pods 3\n",
        r#"pods{a="\\ \" \n",b="ö"} 0.5"#,
        "\n",
    );
    assert_eq!(text.finish(), expected);
}
