use crate::support::browser::{Browser, WIDE};
use crate::support::sample;

#[tokio::test]
async fn in_and_out() {
    let browser = Browser::open(sample::named("visitor"), WIDE, "/repos/nixos-config").await;
    browser.press("Log in").await;
    browser.press("Log in with SSO").await;
    // Back to where it started.
    browser.sees("Start a build").await;
    assert_eq!(browser.path().await, "/repos/nixos-config");

    browser.press("alex").await;
    browser.sees("You stay logged in for 12 hours").await;
    browser.press("Log out").await;
    browser.sees("You see the public repos.").await;
    browser.close().await;
}

#[tokio::test]
async fn a_login_that_did_not_work() {
    let world = sample::named("visitor");
    let browser = Browser::open(world, WIDE, "/login?problem=expired").await;
    browser.sees("Login did not work").await;
    browser.sees("The login expired").await;
    for (problem, text) in [
        ("refused", "The login page refused it."),
        ("not-set-up", "No login is set up on this server."),
        ("unavailable", "The login page does not answer."),
    ] {
        browser.go(&format!("/login?problem={problem}")).await;
        browser.sees(text).await;
    }
    browser.close().await;
}
