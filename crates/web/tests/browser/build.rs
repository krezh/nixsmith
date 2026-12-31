use crate::support::browser::{Browser, WIDE};
use crate::support::sample::{self, BUILD, TREEFMT};
use crate::support::world::Log;

#[tokio::test]
async fn everything_about_a_running_build() {
    let browser = Browser::open(sample::full(), WIDE, "/builds/100").await;
    for text in [
        "a41f09c on main, pushed by alex. 39 of 43 outputs built, 1 failed, running for 1 h 24 min",
        "Evaluated in 2 min",
        "Shared dependencies built in 1 h 7 min",
        "421 derivations that several outputs need, once for all of them. 6,212 more came from",
        "The formatting check found a difference in panel",
        "-    let cards = stage",
        "352 of 361 built, now linux-cachyos-7.4.0",
        "9.2 of 16 GB, grown twice",
        "Waiting for what it needs, or for a free pod",
        "39 built",
        "43 min",
        "shellcheck",
    ] {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        browser.sees(&text).await;
    }
    browser.fits().await;
    browser.close().await;
}

#[tokio::test]
async fn outputs_open_and_close() {
    let browser = Browser::open(sample::full(), WIDE, "/builds/100").await;
    browser.sees("grown twice").await;
    // Loads later, and moves the rows below it.
    browser.sees("let cards = stage").await;
    let laptop = "//button[contains(., 'laptop')]";
    let path = fantoccini::Locator::XPath(laptop);
    let row = browser.client.find(path).await.unwrap();
    row.click().await.unwrap();
    browser.sees("2.1 of 8 GB").await;
    let row = browser.client.find(path).await.unwrap();
    row.click().await.unwrap();
    browser.loses("2.1 of 8 GB").await;
    browser.close().await;
}

#[tokio::test]
async fn finding_an_output() {
    let browser = Browser::open(sample::full(), WIDE, "/builds/100").await;
    browser.write("input[type=search]", "Tracy").await;
    browser.loses("laptop").await;
    browser.sees("panel-tracy").await;
    browser.write("input[type=search]", "?").await;
    browser.sees("No output matches.").await;
    browser.close().await;
}

#[tokio::test]
async fn cancelling_and_trying_again() {
    let browser = Browser::open(sample::full(), WIDE, "/builds/100").await;
    browser.press("Cancel build").await;
    browser.press("Keep building").await;
    assert!(browser.server.asked().is_empty());

    browser.press("Cancel build").await;
    browser.sees("Running pods stop").await;
    browser.click("dialog[open] .btn:not(.line)").await;
    browser.sees("Cancelled by alex").await;
    browser.press("Try again").await;
    browser.click("dialog[open] .btn:not(.line)").await;
    browser.sees("Cancel build").await;
    assert_eq!(browser.server.asked(), ["cancel 100", "retry 100"]);
    browser.close().await;
}

#[tokio::test]
async fn failing_again_in_another_way() {
    let browser = Browser::open(sample::full(), WIDE, "/builds/100").await;
    browser.sees("- let cards = stage").await;
    browser.server.change(|world| {
        let details = world.details.get_mut(&BUILD).unwrap();
        details.build.started_at += 60;
        let log = Log::new("the disk is full now\n", true);
        world.logs.insert(TREEFMT.into(), log);
    });
    browser.sees("the disk is full now").await;
    browser.loses("- let cards = stage").await;
    browser.close().await;
}

#[tokio::test]
async fn a_flake_that_cannot_be_evaluated() {
    let browser = Browser::open(sample::named("failed"), WIDE, "/builds/100").await;
    browser.sees("pushed by alex, failed after 12 s").await;
    browser.sees("The flake could not be evaluated").await;
    browser.sees("syntax error, unexpected end of file").await;
    browser.press("Read the evaluation log").await;
    browser.sees("evaluating…").await;
    assert_eq!(browser.path().await, "/builds/100/evaluation");
    browser.close().await;
}

#[tokio::test]
async fn a_flake_without_outputs() {
    let browser = Browser::open(sample::named("empty"), WIDE, "/builds/100").await;
    browser.sees("Evaluated in 38 s").await;
    browser.sees("The flake has no packages, checks,").await;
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
