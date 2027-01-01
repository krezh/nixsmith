use std::fmt::Write as _;

use leptos::html;
use leptos::prelude::*;
use nixsmith_core::views::BuildBar;
use nixsmith_core::words::{count, duration};
use web_sys::Element;

use crate::clock::use_clock;
use crate::shown_state::{Look, Shown as _};
use crate::size::on_resize;

/// Below this width everything is smaller.
const NARROW: i32 = 600;
/// Stops are only at multiples of this height, so that similar builds are level.
const STEP: f64 = 13.0;

/// The last builds as a line that is higher for those that took longer.
pub fn curve(bars: Memo<Vec<BuildBar>>) -> impl IntoView {
    let size = RwSignal::new((0, 0));
    let place = NodeRef::<html::Div>::new();
    let element = move || place.get().map(|place| -> Element { place.into() });
    on_resize(element, move |place| {
        let now = (place.client_width(), place.client_height());
        if size.get_untracked() != now {
            size.set(now);
        }
    });
    let now = use_clock().now_once();
    let label = move || {
        let bars = bars.read();
        let failed = bars
            .iter()
            .filter(|bar| bar.state.shown().0 == Look::Bad)
            .count();
        format!(
            "Last {}, {failed} failed",
            count(bars.len() as u64, "build")
        )
    };
    let content = move || {
        let (bars, size) = (bars.read(), size.get());
        (size.0 > 0).then(|| {
            let points = points(&bars, size, now);
            let stops = bars.iter().zip(&points).map(|(bar, (x, y))| {
                let (look, name) = bar.state.shown();
                let length = duration(length(bar, now));
                view! {
                    <span
                        class=look.class()
                        style=format!("left:{x:.1}px;top:{y:.1}px")
                        title=format!("{name}, {length}")
                    >
                        <i class="stop"></i>
                    </span>
                }
            });
            view! {
                <svg aria-hidden="true" inner_html=lines(&bars, &points)></svg>
                {stops.collect_view()}
            }
        })
    };
    view! { <div class="curve" role="img" aria-label=label node_ref=place>{content}</div> }
}

fn length(bar: &BuildBar, now: i64) -> i64 {
    (bar.finished_at.unwrap_or(now) - bar.started_at).max(0)
}

fn points(bars: &[BuildBar], (width, height): (i32, i32), now: i64) -> Vec<(f64, f64)> {
    let edge = if width < NARROW { 10.0 } else { 18.0 };
    let (width, height) = (f64::from(width), f64::from(height));
    let gap = (width - 2.0 * edge) / (bars.len().saturating_sub(1).max(1)) as f64;
    let longest = bars.iter().map(|bar| length(bar, now)).max();
    let longest = longest.unwrap_or_default().max(1) as f64;
    // The newest one is always on the right.
    let points = bars.iter().rev().enumerate().map(|(index, bar)| {
        // Short builds would all look the same without the root.
        let share = (length(bar, now) as f64 / longest).sqrt();
        let up = ((height - 36.0) * share / STEP).round() * STEP;
        (width - edge - index as f64 * gap, height - 14.0 - up)
    });
    let mut points: Vec<(f64, f64)> = points.collect();
    points.reverse();
    points
}

/// Each line has the color of the build that it leads to, and goes up or down at 45 degrees.
fn lines(bars: &[BuildBar], points: &[(f64, f64)]) -> String {
    let mut lines = String::new();
    for (bar, ends) in bars.iter().skip(1).zip(points.windows(2)).rev() {
        let [(from_x, from_y), (x, y)] = [ends[0], ends[1]];
        let half = (y - from_y).abs().min(x - from_x) / 2.0;
        let middle = f64::midpoint(from_x, x);
        let look = bar.state.shown().0.class();
        let _ = write!(
            lines,
            r#"<path class="{look}" d="M{from_x:.1} {from_y:.1}H{:.1}L{:.1} {y:.1}H{x:.1}"/>"#,
            middle - half,
            middle + half,
        );
    }
    lines
}
