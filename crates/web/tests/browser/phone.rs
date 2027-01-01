use crate::support::browser::{Browser, PHONE};
use crate::support::sample::{self, MESA};

#[tokio::test]
async fn every_page_fits() {
    let browser = Browser::open(sample::named("problems"), PHONE, "/").await;
    let log = "/builds/100/logs?output=nixosConfigurations.mars";
    for (path, text) in [
        ("/", "homelab-tools"),
        ("/repos/nixos-config", "Pin talosctl"),
        ("/builds/100", "more were already in the cache"),
        ("/show/busy?to=/builds/100", "building hello"),
        (log, "CC [M] mm/memcontrol.o"),
        ("/builds/100/evaluation", "evaluating…"),
        ("/caches", "Needs a password"),
        ("/login", "Log out?"),
        ("/nothing", "There is nothing here"),
    ] {
        browser.go(path).await;
        browser.sees(text).await;
        browser.fits().await;
    }
    browser.close().await;
}

#[tokio::test]
async fn what_was_in_a_cache_fits() {
    let browser = Browser::open(sample::named("cached"), PHONE, "/builds/100").await;
    browser.click(".cached .sh").await;
    browser.sees("treefmt-config").await;
    browser.fits().await;
    browser.close().await;
}

#[tokio::test]
async fn choosing_a_log() {
    let path = "/builds/100/logs?output=nixosConfigurations.mars";
    let browser = Browser::open(sample::full(), PHONE, path).await;
    browser.sees("CC [M] mm/memcontrol.o").await;
    let lists = "return document.querySelectorAll('.drv').length";
    assert_eq!(browser.run(lists).await, 0);
    browser
        .click(&format!(".pick option[value='{MESA}']"))
        .await;
    browser.sees("No output yet").await;
    browser.close().await;
}

#[tokio::test]
async fn dialogs_fit() {
    let browser = Browser::open(sample::full(), PHONE, "/repos/nixos-config").await;
    browser.press("Start a build").await;
    browser.sees("Branch or commit").await;
    browser.fits().await;
    browser.close().await;
}
