use nixsmith_core::views::WorkState;

use crate::support::browser::{Browser, WIDE};
use crate::support::sample::{self, BUILD, KERNEL, TREEFMT};
use crate::support::world::Log;

/// How many lines a log shows.
const LINES: &str = "document.querySelectorAll('.open > .fold .lines div').length";

#[tokio::test]
async fn everything_about_a_running_build() {
    let browser = Browser::open(sample::full(), WIDE, "/builds/100").await;
    for text in [
        "39 of 43 outputs built, 1 failed, running for 1 h 24 min",
        "a41f09c on main, pushed by alex",
        "2 min, 6,212 derivations came from caches",
        "421 built in 1 h 7 min",
        "2 building, 1 waiting, 1 built",
        "NixOS 26.11, 15 Dec",
        "352 of 361 built",
        "97%",
        "9.2 of 16 GB on worker-2",
        "Got more memory twice",
        "Second pod. The one before: The pod was lost with its node",
        "linux-cachyos-7.4.0: ",
        "treefmt The formatting check found a difference in panel",
        "let cards = stage",
        "Waiting for a pod",
        "Built in 31 min",
        "24 more were already in the cache",
    ] {
        browser.sees(text).await;
    }
    browser.fits().await;
    browser.close().await;
}

#[tokio::test]
async fn several_systems_open_one_at_a_time() {
    let browser = Browser::open(sample::full(), WIDE, "/builds/100").await;
    let open = "document.querySelectorAll('.host.open').length";
    browser
        .becomes_true("document.querySelectorAll('.host').length === 2")
        .await;
    browser.becomes_true(&format!("{open} === 0")).await;
    browser.click("[data-moves$=mars] .me").await;
    browser.sees("349 earlier steps").await;
    browser.sees("firmware-20261215").await;
    browser.sees("CC [M] mm/memcontrol.o").await;
    browser.click("[data-moves$=laptop] .me").await;
    browser.sees("81 earlier steps").await;
    browser.loses("349 earlier steps").await;
    browser.becomes_true(&format!("{open} === 1")).await;
    browser.click("[data-moves$=laptop] .me").await;
    browser.loses("81 earlier steps").await;
    browser.close().await;
}

#[tokio::test]
async fn a_single_system_is_open_and_its_steps_close_when_they_are_built() {
    let browser = Browser::open(sample::named("one"), WIDE, "/builds/100").await;
    browser.sees("CC [M] mm/memcontrol.o").await;
    browser.find("[data-nothing='No output yet']").await;
    browser.server.change(|world| {
        world.logs.get_mut(KERNEL).unwrap().add("the last line\n");
        let details = world.details.get_mut(&BUILD).unwrap();
        let mars = &mut details.outputs[1].progress;
        mars.succeeded += 1;
        let kernel = mars.steps.iter_mut().find(|step| step.derivation == KERNEL);
        let kernel = kernel.unwrap();
        kernel.state = WorkState::Succeeded;
        kernel.finished_at = Some(kernel.started_at.unwrap() + 90);
    });
    browser.sees("Built in 1 min").await;
    // Only the log of the other one is left.
    let open = "[...document.querySelectorAll('.steps li.open b')].map(e => e.textContent).join()";
    browser
        .becomes_true(&format!("{open} === 'mesa-26.3.1'"))
        .await;
    browser
        .click(".steps li.done:last-of-type .sh, .steps li.done:nth-last-child(2) .sh")
        .await;
    browser.sees("the last line").await;
    browser.close().await;
}

#[tokio::test]
async fn a_log_that_someone_reads_stays_open() {
    let browser = Browser::open(sample::named("one"), WIDE, "/builds/100").await;
    browser.becomes_true(&format!("{LINES} > 30")).await;
    browser
        .becomes_true("document.querySelector('.steps li.run .lines').scrollTop > 0")
        .await;
    browser
        .run("window.log = document.querySelector('.steps li.run .lines'); log.scrollTop = 0")
        .await;
    browser.becomes_true("log.scrollTop === 0").await;
    browser.server.change(|world| {
        world.logs.get_mut(KERNEL).unwrap().add("the last line\n");
        let details = world.details.get_mut(&BUILD).unwrap();
        let steps = &mut details.outputs[1].progress.steps;
        let kernel = steps.iter_mut().find(|step| step.derivation == KERNEL);
        kernel.unwrap().state = WorkState::Succeeded;
    });
    browser
        .becomes_true("log.textContent.includes('the last line')")
        .await;
    browser.becomes_true("!!log.closest('li.done')").await;
    // Longer than it takes to close.
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    browser
        .becomes_true("!!log.closest('li.open') && log.scrollTop === 0")
        .await;
    browser.close().await;
}

#[tokio::test]
async fn earlier_steps_can_be_shown() {
    let mut world = sample::named("one");
    let mars = &mut world.details.get_mut(&BUILD).unwrap().outputs[1].progress;
    (mars.total, mars.succeeded) = (8, 4);
    let mut first = world.derivations[0].clone();
    first.derivation = first.derivation.replace("glibc-locales", "the-first");
    first.name = "the-first-2.42".into();
    world.derivations.push(first);
    let browser = Browser::open(world, WIDE, "/builds/100").await;
    browser.press("1 earlier step").await;
    browser.sees("the-first-2.42").await;
    browser.loses("1 earlier step").await;
    browser.close().await;
}

#[tokio::test]
async fn a_pod_that_gets_what_it_needs_is_not_waited_for() {
    let browser = Browser::open(sample::named("downloading"), WIDE, "/builds/100").await;
    let text = |name: &str| format!("document.querySelector('[data-moves$={name}]')?.innerText");
    for (name, shown) in [
        ("laptop", "Downloading what it needs, 1 min"),
        ("figlet", "Downloading, 1 min"),
        ("figlet", "Downloading what it needs"),
        ("mars", "linux-cachyos-7.4.0: "),
        ("installer", "Waiting for a pod"),
        ("tmux", "Waiting for a pod"),
    ] {
        let text = text(name);
        browser
            .becomes_true(&format!("{text}?.includes('{shown}')"))
            .await;
    }
    browser.sees("1 building, 1 downloading, 1 waiting").await;
    browser.fits().await;
    browser.server.change(|world| {
        sample::build_package(world, "figlet");
        let details = world.details.get_mut(&BUILD).unwrap();
        let mut outputs = details.outputs.iter_mut();
        let figlet = outputs.find(|output| output.attribute.ends_with(".figlet"));
        figlet.unwrap().state = WorkState::Building;
    });
    browser.sees("building figlet").await;
    browser.close().await;
}

#[tokio::test]
async fn a_package_moves_to_the_others_when_it_is_built() {
    let browser = Browser::open(sample::named("busy"), WIDE, "/builds/100").await;
    browser.sees("building hello").await;
    browser.sees("3 building").await;
    browser.server.change(|world| {
        let details = world.details.get_mut(&BUILD).unwrap();
        let mut outputs = details.outputs.iter_mut();
        let hello = outputs
            .find(|output| output.attribute.ends_with(".hello"))
            .unwrap();
        hello.state = WorkState::Succeeded;
        hello.progress.succeeded = 1;
        hello.progress.period.finished_at = Some(hello.progress.period.started_at.unwrap() + 80);
        hello.progress.steps[0].state = WorkState::Succeeded;
    });
    let hello = "document.querySelector('.pkgs [data-moves$=hello]')";
    browser.becomes_true(&format!("!!{hello}")).await;
    browser
        .becomes_true("document.querySelectorAll('.jobs .job').length === 2")
        .await;
    // Its log is still there.
    browser.sees("Built in 1 min").await;
    browser.click(".pkgs [data-moves$=hello] .sh").await;
    browser
        .becomes_true(&format!("{hello}.textContent.includes('building hello')"))
        .await;
    browser.close().await;
}

#[tokio::test]
async fn a_flake_that_is_being_evaluated() {
    let browser = Browser::open(sample::named("evaluating"), WIDE, "/builds/100").await;
    browser.sees("Evaluating, running for 1 min").await;
    browser.sees("Evaluating the flake").await;
    browser.sees("evaluating nixosConfigurations.mars").await;
    browser.server.change(|world| {
        let log = world.logs.get_mut("evaluation").unwrap();
        log.add("evaluating packages\n");
    });
    browser.sees("evaluating packages").await;
    browser.server.change(|world| *world = sample::full());
    browser.sees("Flake evaluated").await;
    browser
        .becomes_true("!document.querySelector('.start.open')")
        .await;
    browser.close().await;
}

#[tokio::test]
async fn lines_have_the_colors_of_what_they_lead_to() {
    let browser = Browser::open(sample::full(), WIDE, "/builds/100").await;
    let looks = "document.querySelector('.net')?.dataset.looks";
    browser
        .becomes_true(&format!("{looks} === 'done run bad done done hit'"))
        .await;
    browser
        .server
        .change(|world| *world = sample::named("cached"));
    browser.becomes_true(&format!("{looks} === 'hit'")).await;
    browser
        .sees("All 43 outputs were already in the cache")
        .await;
    browser.close().await;
}

#[tokio::test]
async fn finding_an_output() {
    let browser = Browser::open(sample::full(), WIDE, "/builds/100").await;
    browser.write("input[type=search]", "Tracy").await;
    browser.loses("laptop").await;
    browser.sees("panel-tracy").await;
    browser.write("input[type=search]", "?").await;
    browser.sees("No output has this name.").await;
    browser.close().await;
}

#[tokio::test]
async fn what_was_in_a_cache_is_folded_away() {
    let browser = Browser::open(sample::full(), WIDE, "/builds/100").await;
    browser.sees("24 more were already in the cache").await;
    browser.loses("shellcheck").await;
    browser.click(".cached .sh").await;
    browser.sees("shellcheck").await;
    browser.fits().await;
    browser.click(".cached .sh").await;
    browser.loses("shellcheck").await;

    browser.write("input[type=search]", "shellcheck").await;
    browser.sees("Already in the cache").await;
    browser.sees("shellcheck").await;
    let sections = "document.querySelectorAll('.tree .cap').length";
    browser.becomes_true(&format!("{sections} === 0")).await;
    browser.close().await;
}

#[tokio::test]
async fn an_error_is_shown_once_where_it_happened() {
    let mut world = sample::full();
    let details = world.details.get_mut(&BUILD).unwrap();
    let hello = sample::HELLO;
    for output in &mut details.outputs {
        let state = match output.attribute.as_str() {
            "packages.x86_64-linux.hello" => WorkState::Failed,
            "nixosConfigurations.venus" => WorkState::DependencyFailed,
            _ => continue,
        };
        output.state = state;
        output.failed_derivation = Some(hello.into());
    }
    let browser = Browser::open(world, WIDE, "/builds/100").await;
    browser.sees("Not built, hello failed").await;
    browser.sees("hello The build of it failed").await;
    browser.loses("It needs hello").await;
    browser.close().await;
}

#[tokio::test]
async fn cancelling_and_trying_again() {
    let browser = Browser::open(sample::full(), WIDE, "/builds/100").await;
    browser.press("Cancel build").await;
    browser.press("Keep building").await;
    assert!(!browser.server.asked().contains(&"cancel 100".into()));

    browser.press("Cancel build").await;
    browser.sees("Running pods stop").await;
    browser.click("dialog[open] .btn:not(.line)").await;
    browser.sees("Cancelled by alex").await;
    browser.press("Try again").await;
    browser.click("dialog[open] .btn:not(.line)").await;
    browser.sees("Cancel build").await;
    let mut asked = browser.server.asked();
    asked.retain(|what| !what.starts_with("follow"));
    assert_eq!(asked, ["cancel 100", "retry 100"]);
    browser.close().await;
}

#[tokio::test]
async fn failing_again_in_another_way() {
    let browser = Browser::open(sample::full(), WIDE, "/builds/100").await;
    browser.sees("let cards = stage").await;
    browser.server.change(|world| {
        let details = world.details.get_mut(&BUILD).unwrap();
        details.build.started_at += 60;
        let log = Log::new("the disk is full now\n", true);
        world.logs.insert(TREEFMT.into(), log);
    });
    browser.sees("the disk is full now").await;
    browser.loses("let cards = stage").await;
    browser.close().await;
}

#[tokio::test]
async fn a_flake_that_cannot_be_evaluated() {
    let browser = Browser::open(sample::named("failed"), WIDE, "/builds/100").await;
    browser.sees("Failed after 12 s").await;
    browser.sees("The flake could not be evaluated").await;
    browser.sees("syntax error, unexpected end of file").await;
    browser.click(".start .sh").await;
    browser.sees("evaluating…").await;
    browser.press("Whole log").await;
    browser.find("#lines").await;
    browser.sees("evaluating…").await;
    assert_eq!(browser.path().await, "/builds/100/evaluation");
    browser.close().await;
}

#[tokio::test]
async fn a_flake_without_outputs() {
    let browser = Browser::open(sample::named("empty"), WIDE, "/builds/100").await;
    browser
        .sees("38 s. The flake has no packages, checks,")
        .await;
    browser.close().await;
}

#[tokio::test]
async fn a_server_that_does_not_answer() {
    let browser = Browser::open(sample::named("broken"), WIDE, "/builds/100").await;
    browser.sees("The build could not be loaded").await;
    browser.server.change(|world| world.is_broken = false);
    browser.press("Try again").await;
    browser.sees("Update flake inputs").await;
    browser.close().await;
}
