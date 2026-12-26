use serde_json::json;

use crate::support::browser::{Browser, WIDE};
use crate::support::sample;
use crate::support::world::World;

const FIELD: &str = "input[type=search]";
const FOCUSED: &str = "return document.activeElement.type";

#[tokio::test]
async fn its_builds() {
    let browser = Browser::open(sample::full(), WIDE, "/repos/nixos-config").await;
    for text in [
        "39 of 43 outputs built, 1 failed",
        "PR #218 by alex",
        "The author is not part of the team",
        "1 of 43 outputs failed",
        "A newer commit replaced this one",
        "42 outputs, 41 from the cache",
    ] {
        browser.sees(text).await;
    }
    browser.fits().await;
    // There is nothing to see about a build that was not allowed.
    let links = browser
        .run("return document.querySelectorAll('a.bld').length")
        .await;
    assert_eq!(links, json!(7));
    browser.click("a.row.bld").await;
    browser.sees("Shared dependencies built").await;
    assert_eq!(browser.path().await, "/builds/100");
    browser.close().await;
}

#[tokio::test]
async fn searching_and_filtering() {
    let browser = Browser::open(sample::full(), WIDE, "/repos/nixos-config").await;
    browser.write(FIELD, "HEL").await;
    browser.loses("Reformat panel").await;
    browser.write(FIELD, "LO").await;
    browser.sees("Update hello").await;
    assert_eq!(browser.run(FOCUSED).await, json!("search"));
    browser.write(FIELD, "x").await;
    browser.sees("No build matches.").await;

    browser.go("/repos/nixos-config").await;
    browser.click("select option[value=failed]").await;
    browser.loses("Update hello").await;
    browser.sees("Reformat panel").await;
    let chosen = browser
        .run("return document.querySelector('select').value")
        .await;
    assert_eq!(chosen, json!("failed"));
    browser.close().await;
}

/// The first page ends with build 93.
fn with_older_builds() -> World {
    let mut world = sample::full();
    let last = world.builds.last_mut().unwrap();
    last.title = Some("Older build 93".into());
    let last = last.clone();
    for id in (75..93).rev() {
        let mut build = last.clone();
        build.id = id;
        build.title = Some(format!("Older build {id}"));
        world.builds.push(build);
    }
    world
}

#[tokio::test]
async fn new_builds_do_not_hide_older_ones() {
    let browser = Browser::open(with_older_builds(), WIDE, "/repos/nixos-config").await;
    browser.press("Show older builds").await;
    browser.sees("Older build 85").await;
    // More than fit on the first page.
    browser.server.change(|world| {
        for id in 101..=110 {
            let mut build = world.builds[0].clone();
            build.id = id;
            build.title = Some(format!("New build {id}"));
            world.builds.insert(0, build);
        }
    });
    for id in [110, 103, 102, 101] {
        browser.sees(&format!("New build {id}")).await;
    }
    for id in [93, 92, 85] {
        browser.sees(&format!("Older build {id}")).await;
    }
    let ids = "[...document.querySelectorAll('a.bld')].map(e => +e.href.split('/').pop())";
    let sorted = format!("{ids}.every((id, i, all) => i === 0 || all[i - 1] > id)");
    browser.becomes_true(&sorted).await;
    browser.close().await;
}

#[tokio::test]
async fn older_builds_of_another_filter_are_not_added() {
    let mut world = with_older_builds();
    world.holds_older = true;
    let browser = Browser::open(world, WIDE, "/repos/nixos-config").await;
    browser.press("Show older builds").await;
    browser.server.was_asked("older").await;
    browser.write(FIELD, "Update hello").await;
    browser.loses("Reformat panel").await;
    browser.server.change(|world| world.holds_older = false);
    browser.server.was_asked("older answered").await;
    // Only what arrives after that answer.
    browser.server.change(|world| {
        let mut build = world.builds[0].clone();
        build.id = 101;
        build.title = Some("Update hello again".into());
        world.builds.insert(0, build);
    });
    browser.sees("Update hello again").await;
    assert!(!browser.text().await.contains("Older build"));
    browser.close().await;
}

#[tokio::test]
async fn older_builds() {
    let browser = Browser::open(with_older_builds(), WIDE, "/repos/nixos-config").await;
    browser.press("Show older builds").await;
    browser.sees("Older build 85").await;
    browser.press("Show older builds").await;
    browser.sees("Older build 77").await;
    browser.press("Show older builds").await;
    browser.sees("Older build 75").await;
    browser.loses("Show older builds").await;
    browser.close().await;
}

#[tokio::test]
async fn starting_a_build() {
    let browser = Browser::open(sample::full(), WIDE, "/repos/nixos-config").await;
    browser.press("Start a build").await;
    let field = browser.find("#reference").await;
    let name = field.prop("value").await.unwrap();
    assert_eq!(name.as_deref(), Some("main"));

    field.clear().await.unwrap();
    browser.write("#reference", "gone").await;
    browser.click("dialog[open] .btn:not(.line)").await;
    browser.sees("here is no branch or commit gone").await;

    field.clear().await.unwrap();
    browser.write("#reference", "main").await;
    browser.click("dialog[open] .btn:not(.line)").await;
    browser.sees("Shared dependencies built").await;
    assert_eq!(browser.path().await, "/builds/100");
    let asked = ["start nixos-config gone", "start nixos-config main"];
    assert_eq!(browser.server.asked(), asked);
    browser.close().await;
}

#[tokio::test]
async fn nothing_was_pushed_yet() {
    let browser = Browser::open(sample::named("new"), WIDE, "/repos/nixos-config").await;
    browser.sees("No builds yet").await;
    let text = "The next push to main starts a build, or start one now.";
    browser.sees(text).await;
    browser.close().await;
}

#[tokio::test]
async fn pushes_that_do_not_arrive() {
    let browser = Browser::open(sample::named("problems"), WIDE, "/repos/nixos-config").await;
    browser.sees("New pushes do not arrive.").await;
    browser.sees("Checked 1 min ago").await;
    browser.close().await;
}

#[tokio::test]
async fn only_the_group_can_start_builds() {
    let mut world = sample::full();
    world.me.may_act = false;
    let browser = Browser::open(world, WIDE, "/repos/nixos-config").await;
    browser.sees("Reformat panel").await;
    browser.sees("alex").await;
    assert!(!browser.text().await.contains("Start a build"));
    browser.go("/builds/100").await;
    browser.sees("Shared dependencies built").await;
    assert!(!browser.text().await.contains("Cancel build"));
    browser.close().await;
}
