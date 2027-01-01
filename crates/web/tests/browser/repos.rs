use crate::support::browser::{Browser, WIDE};
use crate::support::sample;

#[tokio::test]
async fn every_repo_with_its_newest_build() {
    let browser = Browser::open(sample::full(), WIDE, "/").await;
    browser
        .sees("2 of 2 pods are building, for 1 build. 1 build waits")
        .await;
    browser
        .sees("39 of 43 outputs, started 1 h 24 min ago")
        .await;
    browser.sees("Built in 9 min, 40 min ago").await;
    browser.sees("Failed after 20 min, 3 h ago").await;
    browser.sees("Built in 1 min, yesterday").await;
    browser.sees("The last 18 builds.").await;
    let stops = "document.querySelectorAll('.curve .stop').length === 4 * 18";
    browser.becomes_true(stops).await;
    browser.fits().await;

    browser.click("a.repo").await;
    browser.sees("GitHub, builds main").await;
    assert_eq!(browser.path().await, "/repos/nixos-config");
    browser.close().await;
}

#[tokio::test]
async fn visitors_see_the_public_ones() {
    let browser = Browser::open(sample::named("visitor"), WIDE, "/").await;
    browser.sees("You see the public repos.").await;
    browser.sees("containers").await;
    assert!(!browser.text().await.contains("homelab-tools"));
    browser.close().await;
}

#[tokio::test]
async fn no_repos_yet() {
    let browser = Browser::open(sample::named("empty"), WIDE, "/").await;
    browser.sees("No repos yet").await;
    browser.sees("kind: Repository").await;
    browser.close().await;
}

#[tokio::test]
async fn it_can_be_tried_again_after_an_error() {
    let browser = Browser::open(sample::named("broken"), WIDE, "/").await;
    browser.sees("The repos could not be loaded").await;
    browser.server.change(|world| world.is_broken = false);
    browser.press("Try again").await;
    browser.sees("homelab-tools").await;
    browser.close().await;
}

#[tokio::test]
async fn unknown_addresses() {
    let browser = Browser::open(sample::full(), WIDE, "/nothing/here").await;
    for path in ["/repos/unknown", "/builds/1", "/builds/1/logs", "/builds/x"] {
        browser.sees("There is nothing here").await;
        browser.go(path).await;
    }
    browser.sees("There is nothing here").await;
    browser.press("See all repos").await;
    browser.sees("homelab-tools").await;
    browser.close().await;
}
