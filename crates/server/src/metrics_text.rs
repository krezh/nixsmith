use std::fmt::{Display, Write};

/// Metrics in the text format of Prometheus.
#[derive(Default)]
pub struct MetricsText(String);

impl MetricsText {
    pub const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

    /// Has to come before the values of a metric.
    pub fn describe(&mut self, name: &str, kind: &str, help: &str) {
        self.line(format_args!("# HELP {name} {help}"));
        self.line(format_args!("# TYPE {name} {kind}"));
    }

    pub fn value(&mut self, name: &str, labels: &[(&str, &str)], value: impl Display) {
        let labels = labels.iter().map(|(label, value)| {
            let value = value.replace('\\', r"\\").replace('"', "\\\"");
            format!("{label}=\"{}\"", value.replace('\n', r"\n"))
        });
        let labels = labels.collect::<Vec<_>>().join(",");
        if labels.is_empty() {
            self.line(format_args!("{name} {value}"));
        } else {
            self.line(format_args!("{name}{{{labels}}} {value}"));
        }
    }

    pub fn finish(self) -> String {
        self.0
    }

    fn line(&mut self, line: impl Display) {
        writeln!(self.0, "{line}").expect("writing to a string cannot fail");
    }
}

#[cfg(test)]
#[path = "metrics_text_test.rs"]
mod tests;
