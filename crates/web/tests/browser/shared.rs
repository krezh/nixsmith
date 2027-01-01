use crate::support::browser::{Browser, PHONE, WIDE};
use crate::support::sample::{self, BUILD};
use crate::support::sharing::{go_on, path};

/// The names of those that have a place for a log, with a star for those that are open.
const PLACES: &str = "[...document.querySelectorAll('.shared .jobs > .job')].map(job =>
    job.querySelector('b').firstChild.data.split('-')[0] + (job.matches('.open') ? '*' : '')).join(' ')";

async fn has_places(browser: &Browser, places: &str) {
    browser
        .becomes_true(&format!("{PLACES} === '{places}'"))
        .await;
}

async fn click(browser: &Browser, name: &str) {
    browser
        .click(&format!("[data-moves='{}'] .sh", path(name)))
        .await;
}

#[tokio::test]
async fn what_is_built_for_several_outputs() {
    let browser = Browser::open(sample::named("sharing"), WIDE, "/builds/100").await;
    for text in [
        "8 of 20 built, running for 12 min",
        "linux-cachyos-7.4.0",
        "for mars and laptop",
        "for mars, laptop and 2 more",
        "Compiling mesa-26.3.1/39.c",
        "bluez-5.88",
        "3 more are waiting",
        "8 built",
        "Waiting for linux-cachyos, mesa and 10 more",
    ] {
        browser.sees(text).await;
    }
    browser.fits().await;
    browser.loses("polkit-128").await;
    browser.click(".more:nth-of-type(1) .sh").await;
    browser.sees("polkit-128").await;
    browser.write("input[type=search]", "mars").await;
    browser.loses("Shared dependencies").await;
    browser.close().await;
}

#[tokio::test]
async fn the_next_one_takes_the_place_of_what_is_built() {
    let browser = Browser::open(sample::named("sharing"), WIDE, "/builds/100").await;
    has_places(&browser, "linux* mesa* systemd*").await;
    browser.server.change(|world| go_on(world, "mesa-26.3.1"));
    has_places(&browser, "linux* qt6* systemd*").await;
    browser.sees("Compiling qt6-qtbase-6.11.2/39.c").await;
    browser.sees("9 built").await;
    browser.sees("2 more are waiting").await;
    // The place of the one that was started is taken too.
    let next = "document.querySelector('.next > li b').firstChild.data";
    browser
        .becomes_true(&format!("{next} === 'qt6-qtdeclarative-6.11.2'"))
        .await;

    // Who closed a log wants the next one in that place closed too.
    click(&browser, "systemd-259.1").await;
    browser.server.change(|world| go_on(world, "systemd-259.1"));
    has_places(&browser, "linux* qt6* pipewire").await;
    browser.close().await;
}

#[tokio::test]
async fn a_log_that_someone_reads_keeps_its_place() {
    let browser = Browser::open(sample::named("sharing"), WIDE, "/builds/100").await;
    let log = format!(
        "document.querySelector(\"[data-moves='{}'] .lines\")",
        path("mesa-26.3.1")
    );
    browser.becomes_true(&format!("{log}?.scrollTop > 0")).await;
    browser.run(&format!("{log}.scrollTop = 0")).await;
    browser.server.change(|world| go_on(world, "mesa-26.3.1"));
    has_places(&browser, "linux* mesa* systemd* qt6*").await;
    // Longer than it takes to leave.
    tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
    has_places(&browser, "linux* mesa* systemd* qt6*").await;
    browser
        .run(&format!("{log}.scrollTop = {log}.scrollHeight"))
        .await;
    has_places(&browser, "linux* systemd* qt6*").await;
    browser.close().await;
}

#[tokio::test]
async fn logs_move_without_a_jump_and_leave_no_hole() {
    let browser = Browser::open(sample::named("sharing"), WIDE, "/builds/100").await;
    browser.sees("Compiling mesa-26.3.1/39.c").await;
    // How far anything moves between two pictures.
    let film = "window.list = document.querySelector('.shared .jobs');
        window.film = [];
        const all = [...list.children];
        const look = () => {
            const from = list.getBoundingClientRect();
            film.push(all.flatMap(item => {
                const at = item.getBoundingClientRect();
                return [at.x - from.x, at.y - from.y, at.width, at.height];
            }));
            if (film.length < 400) requestAnimationFrame(look);
        };
        look();";
    browser.run(film).await;
    click(&browser, "mesa-26.3.1").await;
    click(&browser, "mesa-26.3.1").await;
    click(&browser, "mesa-26.3.1").await;
    has_places(&browser, "linux* mesa systemd*").await;
    let is_still = "!document.querySelector('[data-moving]')";
    browser.becomes_true(is_still).await;
    let steps = "(() => {
        const steps = film.slice(1).map((now, index) =>
            Math.max(...now.map((value, part) => Math.abs(value - film[index][part]))));
        return steps.filter(step => step > 1).length > 5 && Math.max(...steps) < 200;
    })()";
    browser.becomes_true(steps).await;
    // The items fill the list, except for the lines between them.
    let filled = "(() => {
        const area = element => element.offsetWidth * element.offsetHeight;
        const items = [...list.children].reduce((sum, item) => sum + area(item), 0);
        return area(list) - items < 6000;
    })()";
    browser.becomes_true(filled).await;
    let at_end = "[...list.querySelectorAll('.open .lines')].every(lines =>
        lines.scrollHeight - lines.clientHeight - lines.scrollTop < 2)";
    browser.becomes_true(at_end).await;
    browser.fits().await;
    browser.close().await;
}

#[tokio::test]
async fn one_that_failed() {
    let browser = Browser::open(sample::named("unshared"), WIDE, "/builds/100").await;
    for text in [
        "1 failed, 17 of 20 built",
        "implicit declaration of function",
        "2 were not built, because they need mesa-26.3.1",
        "Not built, mesa failed",
        "17 built",
    ] {
        browser.sees(text).await;
    }
    // The systems do not repeat it.
    browser.loses("It needs mesa").await;
    let errors = "document.querySelectorAll('.why').length";
    browser.becomes_true(&format!("{errors} === 1")).await;
    browser.fits().await;
    browser.close().await;
}

#[tokio::test]
async fn it_closes_when_everything_is_built() {
    let browser = Browser::open(sample::named("sharing"), WIDE, "/builds/100").await;
    browser.sees("8 built").await;
    browser.server.change(|world| {
        let all = world.details[&BUILD].shared_derivations.clone();
        for shared in all {
            go_on(world, &shared.details.name);
        }
    });
    browser.sees("20 built in 12 min").await;
    browser.loses("curl-8.19.0").await;
    browser.click(".shared > .sh").await;
    browser.sees("curl-8.19.0").await;
    browser.close().await;
}

#[tokio::test]
async fn it_closes_when_nobody_scrolled_but_the_lines_became_taller() {
    let browser = Browser::open(sample::named("sharing"), WIDE, "/builds/100").await;
    browser.sees("Compiling mesa-26.3.1/39.c").await;
    let taller = "const style = document.createElement('style');
        style.textContent = '.lines div { line-height: 2.2 }';
        document.head.append(style)";
    browser.run(taller).await;
    browser.server.change(|world| {
        let all = world.details[&BUILD].shared_derivations.clone();
        for shared in all {
            go_on(world, &shared.details.name);
        }
    });
    browser.click(".shared > .sh").await;
    browser.sees("curl-8.19.0").await;
    browser.close().await;
}

#[tokio::test]
async fn it_fits_on_a_phone() {
    for name in ["sharing", "unshared", "full"] {
        let browser = Browser::open(sample::named(name), PHONE, "/builds/100").await;
        browser.sees("Shared dependencies").await;
        browser.fits().await;
        browser.close().await;
    }
}
