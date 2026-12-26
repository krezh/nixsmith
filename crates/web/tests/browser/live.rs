//! Pages change by themselves, without being loaded again.

use nixsmith_core::views::WorkState;
use serde_json::json;

use crate::support::browser::{Browser, WIDE};
use crate::support::sample::{self, BUILD, KERNEL};

/// Gone once the page is loaded again.
const MARK: &str = "window.isSame = true";
const IS_SAME: &str = "return window.isSame === true";
/// Everything that can be clicked or typed in.
const KEEP: &str = "window.kept =
    [...document.querySelectorAll('#app a:not(#last), #app button, #app input')]";
const REPLACED: &str = "return kept.filter(e => !e.isConnected).map(e => e.outerHTML)";

#[tokio::test]
async fn a_running_build() {
    let browser = Browser::open(sample::full(), WIDE, "/builds/100").await;
    browser.sees("352 of 361 built").await;
    browser.run(MARK).await;
    browser.write("input[type=search]", "mars").await;
    browser.run(KEEP).await;
    browser.server.change(|world| {
        let details = world.details.get_mut(&BUILD).unwrap();
        let mars = &mut details.outputs[1].progress;
        mars.succeeded = 360;
        mars.building = vec!["nixos-system-mars".into()];
    });
    browser
        .sees("360 of 361 built, now nixos-system-mars")
        .await;
    // Someone who is typing or clicking is not interrupted.
    assert_eq!(browser.run(REPLACED).await, json!([]));
    let focus = browser.run("return document.activeElement.value").await;
    assert_eq!(focus, json!("mars"));

    browser.server.change(sample::finish);
    browser.sees("42 of 43 outputs built, 1 failed, in").await;
    browser.sees("Try again").await;
    assert_eq!(browser.run(IS_SAME).await, json!(true));
    browser.close().await;
}

#[tokio::test]
async fn the_lists() {
    let browser = Browser::open(sample::full(), WIDE, "/").await;
    browser.sees("Update flake inputs").await;
    browser.run(MARK).await;
    let change = |title: &'static str| {
        browser.server.change(move |world| {
            let mut build = world.builds[0].clone();
            build.id += 1;
            build.title = Some(title.into());
            world.repos.repos[0].newest = Some(build.clone());
            world.builds.insert(0, build);
        });
    };
    change("Pushed just now");
    browser.sees("Pushed just now").await;
    browser.click("a.row.repo").await;
    browser.sees("GitHub, builds main").await;
    browser.sees("Reformat panel").await;
    // The last one moves to the next page.
    browser
        .run("[...document.querySelectorAll('a.bld')].at(-1).id = 'last'")
        .await;
    browser.run(KEEP).await;
    change("Pushed after that");
    browser.sees("Pushed after that").await;
    assert_eq!(browser.run(REPLACED).await, json!([]));
    assert_eq!(browser.run(IS_SAME).await, json!(true));
    browser.close().await;
}

#[tokio::test]
async fn a_log_that_is_being_written() {
    let path = "/builds/100/logs?output=nixosConfigurations.mars";
    let browser = Browser::open(sample::full(), WIDE, path).await;
    browser.sees("CC [M] mm/memcontrol.o").await;
    browser.run(MARK).await;
    browser.server.change(|world| {
        let log = world.logs.get_mut(KERNEL).unwrap();
        log.add(&"one more line\n".repeat(200));
        log.add("the very last line\n");
        log.is_over = true;
    });
    browser.sees("the very last line").await;
    browser.run(KEEP).await;
    browser.server.change(|world| {
        let kernel = world.derivations.iter_mut();
        let kernel = kernel.filter(|found| found.derivation == KERNEL);
        kernel.for_each(|found| found.state = WorkState::Failed);
    });
    browser.sees("For mars, failed on worker-2").await;
    assert_eq!(browser.run(REPLACED).await, json!([]));
    let left = "const l = document.querySelector('#lines');
        return l.scrollHeight - l.scrollTop - l.clientHeight < 30";
    assert_eq!(browser.run(left).await, json!(true), "it follows");
    // It ended, so nobody asks for it again.
    let follow = format!("follow {KERNEL}");
    assert_eq!(browser.server.asked(), [follow]);
    assert_eq!(browser.run(IS_SAME).await, json!(true));
    browser.close().await;
}

/// Browsers allow six connections to one server.
#[tokio::test]
async fn pages_that_were_left_have_no_connections() {
    let browser = Browser::open(sample::full(), WIDE, "/").await;
    let log = "/builds/100/logs?output=nixosConfigurations.mars";
    for path in [
        "/repos/nixos-config",
        "/builds/100",
        log,
        "/builds/100",
        log,
        "/",
    ] {
        browser.go(path).await;
        browser.sees("alex").await;
    }
    for _ in 0..4 {
        browser.click("a.row.repo").await;
        browser.sees("Pin talosctl").await;
        browser.press("Repos").await;
        browser.sees("homelab-tools").await;
    }
    browser.close().await;
}

#[tokio::test]
async fn tabs_in_the_background_have_no_connections() {
    let browser = Browser::open(sample::full(), WIDE, "/builds/100").await;
    for _ in 0..7 {
        browser.sees("352 of 361 built").await;
        let tab = browser.client.new_window(true).await.unwrap();
        browser.client.switch_to_window(tab.handle).await.unwrap();
        browser.go("/builds/100").await;
    }
    browser.sees("352 of 361 built").await;

    // The first one catches up when it is shown again.
    browser.server.change(sample::finish);
    let tabs = browser.client.windows().await.unwrap();
    let first = tabs.into_iter().next().unwrap();
    browser.client.switch_to_window(first).await.unwrap();
    browser.sees("42 of 43 outputs built, 1 failed, in").await;
}
