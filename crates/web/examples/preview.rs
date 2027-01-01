//! Shows the web UI with made-up content on http://localhost:8090. `/show/<name>` switches to
//! another state, such as `empty` or `visitor`. In `busy` and `one`, steps go on and end.

#[path = "../tests/support/mod.rs"]
mod support;

use std::time::Duration;

use nixsmith_core::views::WorkState;
use support::sample::{self, BUILD};
use support::server::Server;
use support::world::World;

#[tokio::main]
async fn main() {
    let server = Server::start("127.0.0.1:8090", sample::full()).await;
    println!("{}", server.url);
    let mut second = 0_usize;
    loop {
        second += 1;
        tokio::time::sleep(Duration::from_secs(1)).await;
        server.change(|world| {
            for (index, log) in world
                .logs
                .values_mut()
                .filter(|log| !log.is_over)
                .enumerate()
            {
                log.add(&format!("line {second} of log {index}\n"));
            }
            if second.is_multiple_of(8) {
                end_a_step(world);
            }
        });
    }
}

/// Ends the first package that is being built, or else the first step of a system.
fn end_a_step(world: &mut World) {
    let details = world.details.get_mut(&BUILD).unwrap();
    let running = details.outputs.iter_mut();
    let mut running: Vec<_> = running
        .filter(|output| output.state == WorkState::Building && output.progress.building.len() != 1)
        .collect();
    let has_systems_only = running.is_empty();
    if has_systems_only {
        running = details.outputs.iter_mut().collect();
        running.retain(|output| output.state == WorkState::Building && output.progress.total == 1);
    }
    let Some(output) = running.into_iter().next() else {
        return;
    };
    let now = details.build.started_at + 84 * 60;
    let mut steps = output.progress.steps.iter_mut();
    let Some(step) = steps.find(|step| step.state == WorkState::Building) else {
        return;
    };
    step.state = WorkState::Succeeded;
    step.finished_at = Some(now.max(step.started_at.unwrap_or(now) + 9));
    output.progress.succeeded += 1;
    output.progress.building.remove(0);
    if output.progress.succeeded == output.progress.total {
        output.state = WorkState::Succeeded;
        output.progress.period.finished_at = step.finished_at;
        details.build.outputs.succeeded += 1;
    }
    if let Some(log) = world.logs.get_mut(&step.derivation) {
        log.is_over = true;
    }
}
