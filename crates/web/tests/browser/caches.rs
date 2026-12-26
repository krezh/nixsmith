use crate::support::browser::{Browser, WIDE};
use crate::support::sample;

#[tokio::test]
async fn every_cache() {
    let browser = Browser::open(sample::full(), WIDE, "/caches").await;
    for text in [
        "Public, readable by anyone",
        "412 GB",
        "of 500 GB. Unused results go after 30 days",
        "extra-substituters = https://ci.example.org/cache/main",
        "41 GB, by alex, 2 h ago",
        "Needs a password",
        "nixsmith push private ./result",
    ] {
        browser.sees(text).await;
    }
    browser.fits().await;
    browser.close().await;
}

#[tokio::test]
async fn a_cache_that_is_not_served() {
    let browser = Browser::open(sample::named("problems"), WIDE, "/caches").await;
    browser.sees("private is not served.").await;
    browser.sees("Not served").await;
    browser.close().await;
}

#[tokio::test]
async fn no_caches() {
    let browser = Browser::open(sample::named("empty"), WIDE, "/caches").await;
    browser.sees("No caches yet").await;
    browser.server.change(|world| world.me = sample::nobody());
    browser.go("/caches").await;
    browser.sees("No cache is public").await;
    browser.server.change(|world| world.is_broken = true);
    browser.go("/caches").await;
    browser.sees("The caches could not be loaded").await;
    browser.close().await;
}
