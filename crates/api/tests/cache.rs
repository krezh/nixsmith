mod support;

use std::time::Duration;

use nixsmith_cache::{NarInfo, SigningKey, Upstream, UpstreamClient};
use nixsmith_core::StorePath;
use reqwest::StatusCode;
use sqlx::{PgPool, query, query_as, query_scalar};
use support::{LIBRARY, PROGRAM, SYSTEM, Server, compress, nar_info_of, new_path};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

#[sqlx::test(migrations = false)]
async fn an_uploaded_path_can_be_downloaded(pool: PgPool) {
    let server = Server::start(pool).await;
    assert_eq!(
        server.add("public", LIBRARY, &[LIBRARY]).await.status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        server.add("public", PROGRAM, &[LIBRARY]).await.status(),
        StatusCode::NO_CONTENT
    );

    let response = server
        .get(&format!("public/{}", nar_info_of(PROGRAM)))
        .send();
    let text = response.await.unwrap().text().await.unwrap();
    let nar_info: NarInfo = text.parse().unwrap();
    assert_eq!(nar_info.info.path, PROGRAM.parse::<StorePath>().unwrap());
    assert_eq!(nar_info.info.nar_size, PROGRAM.len() as u64);
    assert_eq!(nar_info.info.references, [LIBRARY.parse().unwrap()]);
    let public_key = server.key.public();
    assert!(public_key.verifies(&nar_info.info, &nar_info.signatures[0]));

    let url = text.lines().find_map(|l| l.strip_prefix("URL: ")).unwrap();
    let response = server.get(&format!("public/{url}")).send().await.unwrap();
    let file = response.bytes().await.unwrap();
    assert_eq!(zstd::decode_all(&*file).unwrap(), PROGRAM.as_bytes());
    // The other cache does not have it, so it does not hand it out either.
    let other = server.get(&format!("private/{url}")).bearer_auth("read");
    assert_eq!(other.send().await.unwrap().status(), StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = false)]
async fn a_damaged_or_unfinished_upload_never_becomes_visible(pool: PgPool) {
    let server = Server::start(pool).await;
    let mut cut_off = compress(&[7; 100_000]).await;
    cut_off.pop();
    for body in [cut_off, b"not zstd".to_vec(), Vec::new()] {
        let request = server.put("public/upload/nar").body(body);
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
    let ready: i64 = query_scalar("SELECT count(*) FROM objects")
        .fetch_one(&server.pool)
        .await
        .unwrap();
    assert_eq!(ready, 0);

    // A finished upload stays invisible until it is published with the right hash.
    let uploaded = server.upload("public", b"contents").await;
    let other = server.upload("public", b"other").await;
    let mut wrong = new_path(&uploaded, &[]);
    wrong.nar_hash = other.nar_hash;
    let response = server.publish("public", LIBRARY, &wrong).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let nar_info = format!("public/{}", nar_info_of(LIBRARY));
    assert_eq!(server.status(&nar_info).await, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = false)]
async fn a_path_needs_its_references_first(pool: PgPool) {
    let server = Server::start(pool).await;
    let response = server.add("public", PROGRAM, &[LIBRARY]).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert!(response.text().await.unwrap().contains(LIBRARY));
}

#[sqlx::test(migrations = false)]
async fn a_private_cache_needs_a_password(pool: PgPool) {
    let server = Server::start(pool).await;
    let info = "private/nix-cache-info";
    let nar_info = format!("private/{}", nar_info_of(LIBRARY));
    for path in [info, &nar_info, "private/nar/x.nar.zst"] {
        assert_eq!(server.status(path).await, StatusCode::UNAUTHORIZED);
    }
    let with = |password| server.get(info).basic_auth("any", Some(password)).send();
    assert_eq!(
        with("wrong").await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        with("push").await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(with("read").await.unwrap().status(), StatusCode::OK);
}

#[sqlx::test(migrations = false)]
async fn only_push_tokens_can_upload(pool: PgPool) {
    let server = Server::start(pool).await;
    let upload = format!("{}/public/upload/nar", server.url);
    let body = compress(b"contents").await;
    let anonymous = server.http.put(&upload).body(body.clone());
    let reader = server.http.put(&upload).body(body).bearer_auth("read");
    for request in [anonymous, reader] {
        let status = request.send().await.unwrap().status();
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}

#[sqlx::test(migrations = false)]
async fn paths_from_an_upstream_are_recorded_and_not_needed_again(pool: PgPool) {
    let server = Server::start(pool).await;
    server.add("public", LIBRARY, &[]).await;
    server.add("public", PROGRAM, &[LIBRARY]).await;
    let response = server.add("private", SYSTEM, &[PROGRAM]).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let recorded: Vec<(String, i64, Vec<String>)> = query_as(
        "SELECT path::text, nar_size, refs FROM path_info WHERE scope_id IS NULL ORDER BY path",
    )
    .fetch_all(&server.pool)
    .await
    .unwrap();
    assert_eq!(
        recorded,
        [
            (LIBRARY.into(), LIBRARY.len() as i64, vec![]),
            (PROGRAM.into(), PROGRAM.len() as i64, vec![LIBRARY.into()]),
        ]
    );
    // Only what was uploaded there belongs to the private cache itself.
    let request = server.get(&format!("private/{}", nar_info_of(PROGRAM)));
    let response = request.bearer_auth("read").send().await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = false)]
async fn a_name_can_have_every_letter_that_nix_allows(pool: PgPool) {
    let server = Server::start(pool).await;
    let hash = "3".repeat(32);
    let uploaded = server.upload("public", b"patch").await;
    let address = format!("{hash}-a%3Fb%2Bc%3Dd.patch");
    let response = server
        .publish("public", &address, &new_path(&uploaded, &[]))
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let stored: String = query_scalar("SELECT path::text FROM cache_paths")
        .fetch_one(&server.pool)
        .await
        .unwrap();
    assert_eq!(stored, format!("{hash}-a?b+c=d.patch"));
    let info = format!("public/{}", nar_info_of(&stored));
    assert_eq!(server.status(&info).await, StatusCode::OK);
}

#[sqlx::test(migrations = false)]
async fn answers_of_an_upstream_only_count_with_the_same_keys(pool: PgPool) {
    let server = Server::start(pool).await;
    server.add("public", LIBRARY, &[]).await;
    server.add("public", PROGRAM, &[LIBRARY]).await;
    let upstream = |keys: &[&SigningKey]| {
        [Upstream {
            url: format!("{}/public", server.url),
            public_keys: keys.iter().map(|key| key.public()).collect(),
        }]
    };
    let other = SigningKey::generate("other").unwrap();
    let program: Vec<StorePath> = vec![PROGRAM.parse().unwrap()];
    let client = UpstreamClient::new(server.database.clone()).unwrap();
    // Twice, because the second time the earlier answers are used.
    for _ in 0..2 {
        for (upstreams, missing) in [
            (upstream(&[&server.key]), vec![]),
            (upstream(&[&other]), program.clone()),
            (upstream(&[&other, &server.key]), vec![]),
        ] {
            let found = client.missing(&upstreams, program.clone()).await.unwrap();
            assert_eq!(found, missing);
            let found = client.record_closure(&upstreams, program.clone()).await;
            assert_eq!(found.unwrap(), missing);
        }
    }
}

#[sqlx::test(migrations = false)]
async fn what_an_upstream_deleted_is_missing_even_if_its_size_is_known(pool: PgPool) {
    let server = Server::start(pool).await;
    server.add("public", LIBRARY, &[]).await;
    server.add("public", PROGRAM, &[LIBRARY]).await;
    let upstreams = [Upstream {
        url: format!("{}/public", server.url),
        public_keys: vec![server.key.public()],
    }];
    let client = UpstreamClient::new(server.database.clone()).unwrap();
    let program = || vec![PROGRAM.parse().unwrap()];
    let found = client.record_closure(&upstreams, program()).await;
    assert_eq!(found.unwrap(), []);
    // Two days later.
    query("UPDATE upstream_paths SET checked_at = now() - interval '2 days'")
        .execute(&server.pool)
        .await
        .unwrap();
    query("DELETE FROM cache_paths WHERE path::text = $1")
        .bind(LIBRARY)
        .execute(&server.pool)
        .await
        .unwrap();
    let found = client.record_closure(&upstreams, program()).await;
    assert_eq!(found.unwrap(), [LIBRARY.parse().unwrap()]);
}

#[sqlx::test(migrations = false)]
async fn equal_files_are_stored_once(pool: PgPool) {
    let server = Server::start(pool).await;
    let (a, b, c) = tokio::join!(
        server.upload("public", b"same"),
        server.upload("private", b"same"),
        server.upload("public", b"same"),
    );
    assert_eq!(a, b);
    assert_eq!(a, c);
    let objects: i64 = query_scalar("SELECT count(*) FROM objects")
        .fetch_one(&server.pool)
        .await
        .unwrap();
    assert_eq!(objects, 1);
}

/// Bytes that cannot be compressed, always the same ones.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 1u64;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (state >> 56) as u8
    };
    (0..length).map(|_| next()).collect()
}

async fn download(server: &Server, path: &str) -> Vec<u8> {
    let info = server.get(&format!("public/{}", nar_info_of(path)));
    let info = info.send().await.unwrap().text().await.unwrap();
    let value = |name: &str| {
        let line = info.lines().find(|line| line.starts_with(name)).unwrap();
        line[name.len()..].to_string()
    };
    let file = server.get(&format!("public/{}", value("URL: ")));
    let file = file.send().await.unwrap().bytes().await.unwrap();
    assert_eq!(file.len().to_string(), value("FileSize: "));
    zstd::decode_all(&*file).unwrap()
}

#[sqlx::test(migrations = false)]
async fn similar_nars_share_most_chunks(pool: PgPool) {
    let server = Server::start(pool).await;
    let count = || query_scalar::<_, i64>("SELECT count(*) FROM chunks").fetch_one(&server.pool);
    let first = noise(16 * 1024 * 1024);
    // One part is replaced and becomes longer, so that everything after it moves.
    let mut second = first.clone();
    second.splice(8_000_000..8_000_100, [0; 137]);

    let mut chunks = Vec::new();
    for (path, nar) in [(LIBRARY, &first), (PROGRAM, &second)] {
        let uploaded = server.upload("public", nar).await;
        let response = server
            .publish("public", path, &new_path(&uploaded, &[]))
            .await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        chunks.push(count().await.unwrap());
    }
    assert!(chunks[0] >= 4, "{chunks:?}");
    assert!(chunks[1] <= chunks[0] + 2, "{chunks:?}");
    assert!(download(&server, LIBRARY).await == first);
    assert!(download(&server, PROGRAM).await == second);
}

#[sqlx::test(migrations = false)]
async fn a_broken_connection_adds_nothing(pool: PgPool) {
    let server = Server::start(pool).await;
    let address = server.url.strip_prefix("http://").unwrap();
    let mut connection = TcpStream::connect(address.strip_suffix("/cache").unwrap())
        .await
        .unwrap();
    let body = compress(&noise(16 * 1024 * 1024)).await;
    let head = format!(
        "PUT /cache/public/upload/nar HTTP/1.1\r\nhost: test\r\nauthorization: Bearer push\r\n\
         content-length: {}\r\n\r\n",
        body.len()
    );
    connection.write_all(head.as_bytes()).await.unwrap();
    let most = &body[..body.len() - 1000];
    connection.write_all(most).await.unwrap();

    // Chunks are stored while the rest still arrives. They stay, and another upload can use them.
    let count = |table: &str| {
        let sql = sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}"));
        query_scalar::<_, i64>(sql).fetch_one(&server.pool)
    };
    while count("chunks WHERE state = 'ready'").await.unwrap() == 0 {
        tokio::task::yield_now().await;
    }
    drop(connection);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(count("objects").await.unwrap(), 0);
}
