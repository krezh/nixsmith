use crate::support::browser::{Browser, PHONE, WIDE};
use crate::support::sample;

const ROWS: &str = "document.querySelectorAll('.warns > ul > li').length";

#[tokio::test]
async fn each_has_a_row_on_a_stop_of_its_own() {
    let browser = Browser::open(sample::named("warnings"), WIDE, "/builds/100").await;
    for text in [
        "Warnings",
        "5 from the evaluation",
        "'fonts.mono' has been renamed to/replaced by 'fonts.monospace'",
        "1,400 times",
        "2 more",
    ] {
        browser.sees(text).await;
    }
    browser.becomes_true(&format!("{ROWS} === 3")).await;
    let name = "document.querySelector('.warns b').textContent === 'fonts.mono'";
    browser.becomes_true(name).await;
    browser.loses("system.stateVersion is not set").await;
    // The line to everything else has the color of the build.
    let first = "document.querySelector('.net path').classList.contains('warn')";
    browser.becomes_true(first).await;

    browser.click(".warns .more .sh").await;
    browser.sees("system.stateVersion is not set").await;
    browser.fits().await;
    // They are no outputs.
    browser.write("input[type=search]", "fonts").await;
    browser.loses("from the evaluation").await;
    browser.close().await;
}

#[tokio::test]
async fn a_build_without_any_does_not_mention_them() {
    let browser = Browser::open(sample::named("finished"), WIDE, "/builds/100").await;
    browser.sees("Flake evaluated").await;
    browser.loses("Warnings").await;
    browser.close().await;
}

#[tokio::test]
async fn the_builds_of_a_repo_say_how_many_they_have() {
    let world = sample::named("warnings");
    let address = format!("/repos/{}", world.builds[0].repo);
    let browser = Browser::open(world, WIDE, &address).await;
    browser.sees("5 warnings").await;
    browser.sees("1 warning").await;
    let count = "document.querySelectorAll('.log .warn').length === 2";
    browser.becomes_true(count).await;
    browser.fits().await;
    browser.close().await;
}

#[tokio::test]
async fn they_fit_on_a_phone() {
    let browser = Browser::open(sample::named("warnings"), PHONE, "/builds/100").await;
    browser.sees("5 from the evaluation").await;
    browser.fits().await;
    browser.close().await;
}
