mod support;

use std::time::Duration;

use nixsmith_core::views::{
    BuildDetails, BuildPage, BuildState, BuildSummary, CacheDetails, DerivationDetails, Me,
    RepoList, WorkState,
};
use reqwest::{Method, StatusCode};
use serde_json::json;
use sqlx::{PgPool, query, query_scalar};
use support::events::Events;
use support::git_host::{FakeHost, OLD, serve_repo};
use support::site::{ALEX, Site, VISITOR};
use support::{PUBLIC_URL, Server};

async fn act(site: &Site, path: &str, token: Option<&str>) -> StatusCode {
    let request = site.request(Method::POST, path, token);
    request.send().await.unwrap().status()
}

#[sqlx::test(migrations = false)]
async fn without_login_only_public_repos_are_visible(pool: PgPool) {
    let site = Site::new(pool).await;
    let builds: BuildPage = site.read("builds", None).await;
    let ids: Vec<i64> = builds.builds.iter().map(|build| build.id).collect();
    assert_eq!(ids, [site.open]);
    let builds: BuildPage = site.read("builds", Some(VISITOR)).await;
    let ids: Vec<i64> = builds.builds.iter().map(|build| build.id).collect();
    assert_eq!(ids, [site.closed, site.open]);

    let hidden = format!("builds/{}", site.closed);
    for path in [hidden.clone(), format!("{hidden}/events")] {
        assert_eq!(site.status(&path, None).await, StatusCode::NOT_FOUND);
    }
    let repos: RepoList = site.read("repos", None).await;
    let names: Vec<&str> = repos.repos.iter().map(|repo| repo.name.as_str()).collect();
    assert_eq!((names, repos.activity), (vec!["open"], None));
    let repos: RepoList = site.read("repos", Some(VISITOR)).await;
    assert_eq!(repos.repos.len(), 2);
    assert_eq!(repos.activity.unwrap().waiting_builds, 2);
    let caches: Vec<CacheDetails> = site.read("caches", None).await;
    assert_eq!(caches.len(), 1);
    assert_eq!(caches[0].url, format!("{PUBLIC_URL}/cache/public"));
    let caches: Vec<CacheDetails> = site.read("caches", Some(VISITOR)).await;
    assert_eq!(caches.len(), 2);

    let bad = site.status("builds", Some("unknown")).await;
    assert_eq!(bad, StatusCode::UNAUTHORIZED);
    query("UPDATE sessions SET expires_at = now()")
        .execute(&site.server.pool)
        .await
        .unwrap();
    let expired = site.status("builds", Some(ALEX)).await;
    assert_eq!(expired, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = false)]
async fn a_repo_that_becomes_private_shows_nothing_new(pool: PgPool) {
    let site = Site::new(pool).await;
    let pool = &site.server.pool;
    // The list has to wait for this after it has read which repos are public.
    let mut change = pool.begin().await.unwrap();
    query("LOCK TABLE build_refs")
        .execute(&mut *change)
        .await
        .unwrap();
    let list = site.read::<RepoList>("repos", None);
    let make_private = async {
        let waiting = "SELECT EXISTS (SELECT 1 FROM pg_locks
             WHERE relation = 'build_refs'::regclass AND NOT granted)";
        while !query_scalar::<_, bool>(waiting)
            .fetch_one(pool)
            .await
            .unwrap()
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        sqlx::raw_sql(
            "UPDATE repos SET public_read = false WHERE resource_name = 'open';
             INSERT INTO builds (repo_id, scope_id, commit_id, title)
             SELECT repo_id, scope_id, repeat('9', 40), 'Secret' FROM builds
             JOIN repos ON repos.id = repo_id WHERE resource_name = 'open';",
        )
        .execute(&mut *change)
        .await
        .unwrap();
        change.commit().await.unwrap();
    };
    let (list, ()) = tokio::join!(list, make_private);
    let newest = list.repos[0].newest.as_ref().unwrap();
    assert_eq!(newest.id, site.open);
    let list: RepoList = site.read("repos", None).await;
    assert!(list.repos.is_empty());
}

#[sqlx::test(migrations = false)]
async fn only_the_group_may_act_and_only_from_our_own_pages(pool: PgPool) {
    let site = Site::new(pool).await;
    let cancel = format!("builds/{}/cancel", site.open);
    assert_eq!(act(&site, &cancel, None).await, StatusCode::UNAUTHORIZED);
    let visitor = act(&site, &cancel, Some(VISITOR)).await;
    assert_eq!(visitor, StatusCode::FORBIDDEN);
    let with_cookie = |origin: Option<&str>| {
        let request = site.request(Method::POST, &cancel, None);
        let request = request.header("cookie", format!("a=b; nixsmith_session={ALEX}"));
        match origin {
            Some(origin) => request.header("origin", origin),
            None => request,
        }
    };
    for origin in [None, Some("https://evil.example"), Some("null")] {
        let response = with_cookie(origin).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    let response = with_cookie(Some(PUBLIC_URL)).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let build: BuildDetails = site.read(&format!("builds/{}", site.open), None).await;
    assert_eq!(build.build.state, BuildState::Cancelled);
}

#[sqlx::test(migrations = false)]
async fn builds_can_be_cancelled_and_tried_again(pool: PgPool) {
    let site = Site::new(pool).await;
    let path = format!("builds/{}", site.closed);
    let retry = format!("{path}/retry");
    let running = act(&site, &retry, Some(ALEX)).await;
    assert_eq!(running, StatusCode::CONFLICT);
    let cancel = format!("{path}/cancel");
    assert_eq!(act(&site, &cancel, Some(ALEX)).await, StatusCode::OK);
    assert_eq!(act(&site, &cancel, Some(ALEX)).await, StatusCode::CONFLICT);
    let details: BuildDetails = site.read(&path, Some(ALEX)).await;
    assert_eq!(details.build.state, BuildState::Cancelled);
    assert_eq!(details.build.reason.unwrap(), "Cancelled by Alex");
    assert_eq!(act(&site, &retry, Some(ALEX)).await, StatusCode::OK);
    // It was evaluated already.
    let details: BuildDetails = site.read(&path, Some(ALEX)).await;
    assert_eq!(details.build.state, BuildState::Building);
    assert_eq!(details.build.started_by.unwrap(), "Alex");
    let missing = act(&site, "builds/999/retry", Some(ALEX)).await;
    assert_eq!(missing, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = false)]
async fn a_build_shows_its_progress_live(pool: PgPool) {
    let site = Site::new(pool).await;
    let path = format!("builds/{}/events", site.closed);
    let mut events = Events::open(site.get(&path, Some(VISITOR))).await;
    let before: BuildDetails = events.next().await.unwrap().json();
    // It needs `shared` too, but that is shown apart.
    let secret = &before.outputs[0];
    assert_eq!(secret.attribute, "secret");
    assert_eq!((secret.progress.total, secret.progress.pods.len()), (1, 0));

    let pod = site.pod(site.secret_step).await;
    let database = &site.server.database;
    let nodes = [(pod.attempt, "node-1".to_owned())];
    database.record_nodes(&nodes).await.unwrap();
    let after: BuildDetails = events.next().await.unwrap().json();
    let pods = &after.outputs[0].progress.pods;
    assert_eq!((pods.len(), pods[0].number), (1, 1));

    site.finish(site.secret_step).await;
    let mut progress = after.outputs[0].progress.clone();
    while progress.succeeded == 0 {
        let next: BuildDetails = events.next().await.unwrap().json();
        progress = next.outputs[0].progress.clone();
    }
    // The last pod stays visible.
    assert_eq!(progress.pods[0].node.as_deref(), Some("node-1"));
    assert!(!progress.pods[0].is_running);
}

#[sqlx::test(migrations = false)]
async fn an_output_that_others_need_is_shown_once(pool: PgPool) {
    let site = Site::new(pool).await;
    let path = format!("builds/{}", site.closed);
    let details: BuildDetails = site.read(&path, Some(VISITOR)).await;
    assert_eq!(details.shared.total, 0);
    let totals = details.outputs.iter();
    let totals = totals.map(|output| (output.attribute.as_str(), output.progress.total));
    assert_eq!(totals.collect::<Vec<_>>(), [("secret", 1), ("shared", 1)]);

    // What is no output is only shown there.
    query("DELETE FROM outputs WHERE attribute = 'shared'")
        .execute(&site.server.pool)
        .await
        .unwrap();
    let details: BuildDetails = site.read(&path, Some(VISITOR)).await;
    assert_eq!((details.shared.total, details.outputs.len()), (1, 1));
    let shared = &details.shared_derivations;
    assert_eq!((shared.len(), &shared[0].needed_by), (1, &vec![0]));
    assert_eq!(shared[0].details.state, WorkState::Waiting);
    let waits_for = &details.outputs[0].waits_for;
    let recipe = support::site::recipe("shared").to_string();
    assert_eq!((waits_for.total, &waits_for.first), (1, &vec![recipe]));

    site.finish(site.shared_step).await;
    let details: BuildDetails = site.read(&path, Some(VISITOR)).await;
    assert_eq!(details.outputs[0].waits_for.total, 0);
    let state = details.shared_derivations[0].details.state;
    assert_eq!(state, WorkState::Succeeded);
    assert_eq!(details.outputs[0].progress.total, 1);
}

#[sqlx::test(migrations = false)]
async fn lists_change_live_but_only_for_who_may_see_it(pool: PgPool) {
    let site = Site::new(pool).await;
    let open = async |path, token| Events::open(site.get(path, token)).await;
    let mut repos = open("repos/events", Some(VISITOR)).await;
    let mut builds = open("builds/events?repo=closed", Some(VISITOR)).await;
    let path = format!("builds/{}/derivations/events?output=secret", site.closed);
    let mut derivations = open(&path, Some(VISITOR)).await;
    let mut nobody = open("builds/events", None).await;
    let before: RepoList = repos.next().await.unwrap().json();
    assert_eq!(before.activity.unwrap().pods, 0);
    let before: BuildPage = builds.next().await.unwrap().json();
    assert_eq!(before.builds[0].id, site.closed);
    let before: Vec<DerivationDetails> = derivations.next().await.unwrap().json();
    assert_eq!((before.len(), &before[0].node), (1, &None));
    let public: BuildPage = nobody.next().await.unwrap().json();
    assert_eq!(public.builds.len(), 1);

    let pod = site.pod(site.secret_step).await;
    let nodes = [(pod.attempt, "node-1".to_owned())];
    site.server.database.record_nodes(&nodes).await.unwrap();
    let after: RepoList = repos.next().await.unwrap().json();
    assert_eq!(after.activity.unwrap().pods, 1);
    let after: Vec<DerivationDetails> = derivations.next().await.unwrap().json();
    assert_eq!(after[0].node.as_deref(), Some("node-1"));

    let cancel = format!("builds/{}/cancel", site.closed);
    assert_eq!(act(&site, &cancel, Some(ALEX)).await, StatusCode::OK);
    let after: BuildPage = builds.next().await.unwrap().json();
    assert_eq!(after.builds[0].state, BuildState::Cancelled);
    // The first change that a visitor without login hears of is about the public repo.
    let cancel = format!("builds/{}/cancel", site.open);
    assert_eq!(act(&site, &cancel, Some(ALEX)).await, StatusCode::OK);
    let public: BuildPage = nobody.next().await.unwrap().json();
    assert_eq!(public.builds.len(), 1);
    assert_eq!(public.builds[0].state, BuildState::Cancelled);
}

#[sqlx::test(migrations = false)]
async fn builds_can_be_found(pool: PgPool) {
    let site = Site::new(pool).await;
    query(
        "INSERT INTO build_refs (build_id, repo_id, kind, name, target_branch, author)
         SELECT id, repo_id, 'branch', 'Feature/x', NULL, 'robin' FROM builds WHERE id = $1
         UNION ALL SELECT id, repo_id, 'pull_request', '12', 'main', 'robin'
         FROM builds WHERE id = $2",
    )
    .bind(site.open)
    .bind(site.closed)
    .execute(&site.server.pool)
    .await
    .unwrap();
    for (filter, expected) in [
        ("repo=open", vec![site.open]),
        ("branch=Feature/x", vec![site.open]),
        ("pull_request=12", vec![site.closed]),
        ("state=building,failed", vec![site.closed, site.open]),
        ("state=failed", vec![]),
        ("search=feature", vec![site.open]),
        ("search=%2312", vec![site.closed]),
        ("search=BBBB", vec![site.closed]),
        ("search=work on open", vec![site.open]),
        ("search=%25", vec![]),
    ] {
        let page: BuildPage = site.read(&format!("builds?{filter}"), Some(ALEX)).await;
        let ids: Vec<i64> = page.builds.iter().map(|build| build.id).collect();
        assert_eq!(ids, expected, "{filter}");
    }
    let first: BuildPage = site.read("builds?limit=1", Some(ALEX)).await;
    assert_eq!(first.next, Some(site.closed));
    let next = format!("builds?limit=1&before={}", site.closed);
    let second: BuildPage = site.read(&next, Some(ALEX)).await;
    assert_eq!((second.builds[0].id, second.next), (site.open, None));
    for bad in ["state=unknown", "stat=failed", "limit=x"] {
        let status = site.status(&format!("builds?{bad}"), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}

#[sqlx::test(migrations = false)]
async fn a_branch_or_a_commit_can_be_built_by_hand(pool: PgPool) {
    let server = Server::start(pool).await;
    let host = FakeHost::new("http://git");
    let repo = serve_repo(&server, "flake", host).await;
    let database = &server.database;
    database.save_default_branch(repo, "main").await.unwrap();
    query(
        "INSERT INTO sessions (token_hash, subject, display_name, may_act, expires_at)
         VALUES (sha256($1::bytea), 'a', 'Alex', true, now() + interval '1 hour')",
    )
    .bind(ALEX)
    .execute(&server.pool)
    .await
    .unwrap();
    let root = server.url.strip_suffix("/cache").unwrap();
    let start = async |repo: &str, reference: &str| {
        let body = json!({"repo": repo, "reference": reference}).to_string();
        let request = server.http.post(format!("{root}/api/v1/builds")).body(body);
        let request = request.header("content-type", "application/json");
        let response = request.bearer_auth(ALEX).send().await.unwrap();
        let status = response.status();
        let body = response.bytes().await.unwrap();
        (status, serde_json::from_slice::<BuildSummary>(&body).ok())
    };
    let main = start("flake", "main").await.1.unwrap();
    assert_eq!(main.title.as_deref(), Some("Add a page"));
    assert_eq!(main.started_by.as_deref(), Some("Alex"));
    assert_eq!((main.refs.len(), main.refs[0].name.as_str()), (1, "main"));
    // Pushes to this branch are not built, so it is only about this commit.
    let feature = start("flake", "feature").await.1.unwrap();
    assert_eq!((feature.refs.len(), feature.state), (0, BuildState::Queued));
    assert!(database.superseded_builds().await.unwrap().is_empty());

    database.fail_build(feature.id, "broken").await.unwrap();
    let again = start("flake", &"b".repeat(40)).await.1.unwrap();
    assert_eq!((again.id, again.state), (feature.id, BuildState::Queued));
    assert_eq!(start("flake", "gone").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(start("flake", OLD).await.0, StatusCode::OK);
    // The host finds this one too, but it could be from anyone.
    let in_a_fork = "c".repeat(40);
    let status = start("flake", &in_a_fork).await.0;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(start("other", "main").await.0, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = false)]
async fn everyone_can_ask_who_they_are(pool: PgPool) {
    let site = Site::new(pool).await;
    let nobody: Me = site.read("me", None).await;
    assert_eq!((nobody.name, nobody.may_act), (None, false));
    let alex: Me = site.read("me", Some(ALEX)).await;
    assert_eq!((alex.name, alex.may_act), (Some("Alex".into()), true));
}

#[sqlx::test(migrations = false)]
async fn failures_name_what_failed_first(pool: PgPool) {
    let site = Site::new(pool).await;
    query(
        "UPDATE step_derivations SET state = CASE step_id WHEN $1 THEN 'failed'
             ELSE 'dependency_failed' END, finished_at = now(),
             failed_dependency_id = CASE step_id WHEN $1 THEN NULL
             ELSE (SELECT derivation_id FROM step_derivations WHERE step_id = $1) END",
    )
    .bind(site.shared_step)
    .execute(&site.server.pool)
    .await
    .unwrap();
    let path = format!("builds/{}", site.closed);
    let details: BuildDetails = site.read(&path, Some(ALEX)).await;
    let failed: Vec<_> = details
        .outputs
        .iter()
        .map(|output| output.failed_derivation.as_deref().unwrap())
        .collect();
    let shared = support::site::recipe("shared").to_string();
    assert_eq!(failed, [&shared, &shared]);
    assert_eq!(details.outputs[1].progress.failed, 1);
}
