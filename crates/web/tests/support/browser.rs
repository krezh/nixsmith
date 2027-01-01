use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::Stdio;
use std::time::Duration;

use fantoccini::elements::Element;
use fantoccini::wd::Capabilities;
use fantoccini::{Client, ClientBuilder, Locator};
use hyper_util::client::legacy::connect::HttpConnector;
use serde_json::json;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Semaphore, SemaphorePermit};
use tokio::time::{Instant, sleep};

use super::server::Server;
use super::world::World;

const LONGEST: Duration = Duration::from_secs(10);

/// Browsers need a lot of memory.
static FREE: Semaphore = Semaphore::const_new(6);

/// A browser with a server of its own.
pub struct Browser {
    pub server: Server,
    pub client: Client,
    /// Where the driver listens.
    driver_address: String,
    session: String,
    _permit: SemaphorePermit<'static>,
    /// Ends when it is dropped.
    _driver: Child,
}

/// Without this, the browser of a test that fails would stay open after its driver ended.
impl Drop for Browser {
    fn drop(&mut self) {
        let Ok(mut driver) = TcpStream::connect(&self.driver_address) else {
            return;
        };
        let request = format!(
            "DELETE /session/{} HTTP/1.1\r\nHost: {}\r\n\r\n",
            self.session, self.driver_address
        );
        // The answer comes when the browser is closed. The driver leaves the connection open.
        if driver.write_all(request.as_bytes()).is_ok() {
            let _ = driver.read(&mut [0]);
        }
    }
}

/// Its port is in what it prints. Nothing if it stopped before that.
async fn start_driver() -> Option<(Child, String)> {
    let mut driver = Command::new("chromedriver")
        .arg("--port=0")
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("chromedriver");
    let mut lines = BufReader::new(driver.stdout.take().unwrap()).lines();
    while let Some(line) = lines.next_line().await.unwrap() {
        if let Some((_, port)) = line.split_once("started successfully on port ") {
            return Some((driver, port.trim_end_matches('.').to_owned()));
        }
    }
    None
}

pub const WIDE: (u32, u32) = (1280, 900);
pub const PHONE: (u32, u32) = (390, 844);

impl Browser {
    pub async fn open(world: World, size: (u32, u32), path: &str) -> Self {
        let permit = FREE.acquire().await.unwrap();
        let server = Server::start("127.0.0.1:0", world).await;
        // It gives up when another program takes the port that it has just chosen.
        let (driver, port) = loop {
            if let Some(started) = start_driver().await {
                break started;
            }
        };
        let options = json!({
            "args": ["--headless", "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage"],
            // Windows cannot be this narrow, but emulated screens can.
            "mobileEmulation": {
                "deviceMetrics": {"width": size.0, "height": size.1, "pixelRatio": 1.0},
            },
        });
        let mut capabilities = Capabilities::new();
        capabilities.insert("goog:chromeOptions".into(), options);
        let driver_address = format!("127.0.0.1:{port}");
        let client = ClientBuilder::new(HttpConnector::new())
            .capabilities(capabilities)
            .connect(&format!("http://{driver_address}"))
            .await
            .unwrap();
        let session = client.session_id().await.unwrap().unwrap();
        let browser = Self {
            server,
            client,
            driver_address,
            session,
            _permit: permit,
            _driver: driver,
        };
        browser.go(path).await;
        browser
    }

    pub async fn go(&self, path: &str) {
        let url = format!("{}{path}", self.server.url);
        self.client.goto(&url).await.unwrap();
    }

    pub async fn find(&self, css: &str) -> Element {
        let wait = self.client.wait().at_most(LONGEST);
        let found = wait.for_element(Locator::Css(css)).await;
        found.unwrap_or_else(|error| panic!("{css}: {error}"))
    }

    pub async fn click(&self, css: &str) {
        self.click_on(Locator::Css(css)).await;
    }

    /// Clicks on the first link or button with this text.
    pub async fn press(&self, text: &str) {
        let path = format!("//*[self::a or self::button][normalize-space()='{text}']");
        self.click_on(Locator::XPath(&path)).await;
    }

    /// Tries until it works, because the page may still be loading. What moves is not clicked,
    /// because the click could land next to it.
    async fn click_on(&self, what: Locator<'_>) {
        let is_still = "document.getAnimations()
            .every(a => a.effect.getComputedTiming().endTime === Infinity)";
        let end = Instant::now() + LONGEST;
        loop {
            self.becomes_true(is_still).await;
            let clicked = match self.client.find(what).await {
                Ok(found) => found.click().await,
                Err(error) => Err(error),
            };
            match clicked {
                Ok(()) => return,
                Err(error) => assert!(Instant::now() < end, "{what:?}: {error}"),
            }
            sleep(Duration::from_millis(50)).await;
        }
    }

    pub async fn write(&self, css: &str, text: &str) {
        self.find(css).await.send_keys(text).await.unwrap();
    }

    pub async fn text(&self) -> String {
        let text = self.run("return document.body.innerText").await;
        // Spaces inside a line depend on the layout.
        let words = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ");
        let lines = text.as_str().unwrap_or_default().lines().map(words);
        lines.collect::<Vec<_>>().join("\n")
    }

    /// Waits until the page says this.
    pub async fn sees(&self, expected: &str) {
        self.until(expected, true).await;
    }

    /// Waits until the page does not say this any more.
    pub async fn loses(&self, unexpected: &str) {
        self.until(unexpected, false).await;
    }

    async fn until(&self, text: &str, is_there: bool) {
        let end = Instant::now() + LONGEST;
        loop {
            let page = self.text().await;
            if page.contains(text) == is_there {
                return;
            }
            assert!(Instant::now() < end, "{text:?}, {is_there}, in:\n{page}");
            sleep(Duration::from_millis(50)).await;
        }
    }

    /// Waits until this JavaScript is true.
    pub async fn becomes_true(&self, script: &str) {
        let end = Instant::now() + LONGEST;
        while self.run(&format!("return {script}")).await != json!(true) {
            if Instant::now() >= end {
                panic!("never true: {script}, in:\n{}", self.text().await);
            }
            sleep(Duration::from_millis(50)).await;
        }
    }

    pub async fn path(&self) -> String {
        let url = self.client.current_url().await.unwrap();
        let query = url.query().map(|query| format!("?{query}"));
        format!("{}{}", url.path(), query.unwrap_or_default())
    }

    pub async fn run(&self, script: &str) -> serde_json::Value {
        self.client.execute(script, Vec::new()).await.unwrap()
    }

    /// Nothing may be cut off at the side, on any screen.
    pub async fn fits(&self) {
        let script = "const d = document.documentElement;
            const wide = [...document.querySelectorAll('#app *')].filter(e =>
                e.getBoundingClientRect().right > d.clientWidth + 1
                && !e.closest('pre, #lines, svg'));
            return wide.map(e => e.tagName + '.' + e.className)";
        let wide = self.run(script).await;
        let path = self.path().await;
        assert_eq!(wide, json!([]), "{path} is wider than the screen");
    }

    /// Ends the session, which ends the browser too.
    pub async fn close(self) {
        self.client.clone().close().await.unwrap();
    }
}
