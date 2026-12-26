use fantoccini::Locator;
use serde_json::json;

use crate::support::browser::{Browser, WIDE};
use crate::support::sample::{self, TREEFMT};
use crate::support::world::Log;

const MARS: &str = "/builds/100/logs?output=nixosConfigurations.mars";

#[tokio::test]
async fn choosing_a_derivation() {
    let browser = Browser::open(sample::full(), WIDE, MARS).await;
    browser
        .sees("For mars, running for 38 min on worker-2")
        .await;
    browser.sees("CC [M] mm/memcontrol.o").await;
    browser.fits().await;
    let menus = "return document.querySelectorAll('.pick').length";
    assert_eq!(browser.run(menus).await, json!(0));

    browser.press("mesa-26.3.1").await;
    browser.sees("No output yet").await;
    browser.server.change(|world| {
        let log = Log::new("Running phase: configurePhase\n", false);
        world.logs.insert(sample::MESA.into(), log);
    });
    browser.sees("Running phase: configurePhase").await;
    let path = browser.path().await;
    assert!(
        path.ends_with(&format!("derivation={}", sample::MESA)),
        "{path}"
    );
    // The address leads to the same log.
    browser.go(&path).await;
    browser.sees("Running phase: configurePhase").await;
    browser.close().await;
}

#[tokio::test]
async fn a_link_cannot_lead_out_of_the_logs() {
    let path = format!("{MARS}&derivation=..");
    let browser = Browser::open(sample::full(), WIDE, &path).await;
    // The first log, as without it.
    browser.sees("CC [M] mm/memcontrol.o").await;
    browser.close().await;
}

#[tokio::test]
async fn searching_in_a_log() {
    let browser = Browser::open(sample::full(), WIDE, MARS).await;
    browser.sees("CC [M] mm/memcontrol.o").await;
    browser.write("input[type=search]", "KVM").await;
    let hits = "return [...document.querySelectorAll('#lines .hit')]
        .every(e => e.textContent.includes('kvm'))
        && document.querySelectorAll('#lines .hit').length";
    browser.find("#lines .hit").await;
    assert_eq!(browser.run(hits).await, json!(3));
    browser.close().await;
}

#[tokio::test]
async fn reading_stops_the_scrolling() {
    let browser = Browser::open(sample::full(), WIDE, MARS).await;
    browser.sees("CC [M] mm/memcontrol.o").await;
    let follow = browser.find("input[type=checkbox]").await;
    assert!(follow.is_selected().await.unwrap());
    browser
        .becomes_true("document.querySelector('#lines').scrollTop > 0")
        .await;
    browser
        .run("document.querySelector('#lines').scrollTop = 0")
        .await;
    browser.find("input[type=checkbox]:not(:checked)").await;
    browser.server.change(|world| {
        let log = world.logs.get_mut(sample::KERNEL).unwrap();
        log.add("a line that comes later\n");
    });
    browser.sees("a line that comes later").await;
    let top = browser
        .run("return document.querySelector('#lines').scrollTop")
        .await;
    assert_eq!(top, json!(0));
    browser.close().await;
}

#[tokio::test]
async fn logs_without_lines() {
    let mut world = sample::full();
    world.logs.insert(
        sample::KERNEL.into(),
        Log {
            is_over: true,
            ..Log::default()
        },
    );
    let browser = Browser::open(world, WIDE, MARS).await;
    browser.sees("The log is empty").await;
    browser.server.change(|world| world.derivations.clear());
    browser.go(MARS).await;
    browser.sees("There is no log").await;
    browser.sees("mars").await;
    browser.close().await;
}

#[tokio::test]
async fn the_plain_text() {
    let path = format!("{MARS}&derivation={TREEFMT}");
    let browser = Browser::open(sample::full(), WIDE, &path).await;
    browser.sees("builder failed with exit code 1").await;
    let link = Locator::LinkText("Plain text");
    let link = browser.client.find(link).await.unwrap();
    let href = link.attr("href").await.unwrap();
    assert_eq!(href, Some(format!("/api/v1/builds/100/logs/{TREEFMT}")));
    browser.close().await;
}
