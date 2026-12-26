use nixsmith_store::MIGRATIONS;
use sqlx::{PgPool, query, query_scalar};

/// Two repos that share one cache, with one build each.
const SEED: &str = "
    INSERT INTO caches (name, public) VALUES ('main', true);
    INSERT INTO repos (resource_name, git_host, owner, name, cache_id, public_read)
        VALUES ('a', 'forgejo', 'owner', 'a', 1, true), ('b', 'forgejo', 'owner', 'b', 1, false);
    INSERT INTO scopes (cache_id, repo_id, pull_request)
        VALUES (1, NULL, NULL), (1, 1, 7), (1, 1, 8);
    INSERT INTO builds (repo_id, scope_id, commit_id)
        VALUES (1, 1, repeat('a', 40)), (2, 1, repeat('b', 40));
    INSERT INTO derivations (path, name, system)
        VALUES (repeat('0', 32) || '-hello.drv', 'hello', 'x86_64-linux');
    INSERT INTO steps (scope_id, repo_id, kind)
        VALUES (1, 1, 'output'), (1, 2, 'output'), (2, 1, 'output'), (3, 1, 'output');
";
const TRUSTED: i64 = 1;
const PULL_REQUEST_7: i64 = 2;
const PULL_REQUEST_8: i64 = 3;

async fn seed(pool: &PgPool) {
    sqlx::raw_sql(SEED).execute(pool).await.unwrap();
}

/// The name of the constraint that refuses the statement.
async fn refused_by(pool: &PgPool, sql: &'static str) -> String {
    let error = query(sql).execute(pool).await.unwrap_err();
    let error = error.as_database_error().expect("refused by the database");
    error.constraint().expect("a constraint").to_string()
}

async fn plan(pool: &PgPool, step: i64, scope: i64) -> Result<(), sqlx::Error> {
    query("INSERT INTO step_derivations (step_id, scope_id, derivation_id) VALUES ($1, $2, 1)")
        .bind(step)
        .bind(scope)
        .execute(pool)
        .await
        .map(drop)
}

#[sqlx::test(migrator = "MIGRATIONS")]
async fn migrating_twice_changes_nothing(pool: PgPool) {
    seed(&pool).await;
    MIGRATIONS.run(&pool).await.unwrap();
    let builds: i64 = query_scalar("SELECT count(*) FROM builds")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(builds, 2);
}

#[sqlx::test(migrations = false)]
async fn every_earlier_schema_can_be_migrated(pool: PgPool) {
    for migration in MIGRATIONS.iter() {
        MIGRATIONS.run_to(migration.version, &pool).await.unwrap();
    }
    let applied: i64 = query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(applied as usize, MIGRATIONS.iter().count());
}

#[sqlx::test(migrator = "MIGRATIONS")]
async fn a_derivation_is_in_one_unfinished_step_per_scope(pool: PgPool) {
    seed(&pool).await;
    plan(&pool, 1, TRUSTED).await.unwrap();

    let error = plan(&pool, 2, TRUSTED).await.unwrap_err();
    let error = error.as_database_error().unwrap();
    assert_eq!(
        error.constraint(),
        Some("one_unfinished_step_per_derivation")
    );

    query("UPDATE step_derivations SET state = 'failed' WHERE step_id = 1")
        .execute(&pool)
        .await
        .unwrap();
    plan(&pool, 2, TRUSTED).await.unwrap();
}

#[sqlx::test(migrator = "MIGRATIONS")]
async fn scopes_do_not_block_each_other(pool: PgPool) {
    seed(&pool).await;
    plan(&pool, 1, TRUSTED).await.unwrap();
    plan(&pool, 3, PULL_REQUEST_7).await.unwrap();
    plan(&pool, 4, PULL_REQUEST_8).await.unwrap();
}

#[sqlx::test(migrator = "MIGRATIONS")]
async fn a_step_cannot_claim_another_scope(pool: PgPool) {
    seed(&pool).await;
    let error = plan(&pool, 1, PULL_REQUEST_7).await.unwrap_err();
    assert!(
        error
            .as_database_error()
            .unwrap()
            .is_foreign_key_violation()
    );
}

#[sqlx::test(migrator = "MIGRATIONS")]
async fn each_scope_exists_once(pool: PgPool) {
    seed(&pool).await;
    for sql in [
        "INSERT INTO scopes (cache_id) VALUES (1)",
        "INSERT INTO scopes (cache_id, repo_id, pull_request) VALUES (1, 1, 7)",
    ] {
        assert_eq!(
            refused_by(&pool, sql).await,
            "scopes_cache_id_repo_id_pull_request_key"
        );
    }
}

#[sqlx::test(migrator = "MIGRATIONS")]
async fn builds_steps_and_paths_need_a_scope(pool: PgPool) {
    let nullable: Vec<String> = query_scalar(
        "SELECT table_name::text FROM information_schema.columns
         WHERE column_name = 'scope_id' AND is_nullable = 'YES' AND table_schema = 'public'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    // Without a scope, path_info describes an upstream cache's path.
    assert_eq!(nullable, ["path_info"]);
}

#[sqlx::test(migrator = "MIGRATIONS")]
async fn a_commit_is_built_once_per_scope(pool: PgPool) {
    seed(&pool).await;
    let again = "INSERT INTO builds (repo_id, scope_id, commit_id) VALUES (1, 1, repeat('a', 40))";
    assert_eq!(
        refused_by(&pool, again).await,
        "builds_repo_id_commit_id_scope_id_key"
    );
}

#[sqlx::test(migrator = "MIGRATIONS")]
async fn a_step_has_one_active_pod(pool: PgPool) {
    seed(&pool).await;
    let first = "INSERT INTO attempts (step_id, token_hash) VALUES (1, sha256('one'))";
    let second = "INSERT INTO attempts (step_id, token_hash) VALUES (1, sha256('two'))";
    query(first).execute(&pool).await.unwrap();
    assert_eq!(
        refused_by(&pool, second).await,
        "one_active_attempt_per_step"
    );

    query("UPDATE attempts SET state = 'lost', finished_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    query(second).execute(&pool).await.unwrap();
}

#[sqlx::test(migrator = "MIGRATIONS")]
async fn store_paths_must_be_valid(pool: PgPool) {
    let bad = "INSERT INTO upstream_paths VALUES ('https://cache', '../../etc/passwd', true)";
    assert_eq!(refused_by(&pool, bad).await, "store_path_check");
}

#[sqlx::test(migrator = "MIGRATIONS")]
async fn path_sizes_and_references_outlive_the_file(pool: PgPool) {
    seed(&pool).await;
    let path = "repeat('1', 32) || '-hello'";
    let sql = format!(
        "INSERT INTO path_info (scope_id, path, nar_size, refs) VALUES (1, {path}, 5, '{{}}');
         INSERT INTO objects (nar_hash, nar_size, file_size) VALUES ('n', 5, 5);
         INSERT INTO cache_paths (scope_id, path, object_id, added_by_kind, added_by)
             SELECT 1, {path}, id, 'user', 'someone' FROM objects;
         DELETE FROM cache_paths;
         DELETE FROM objects;"
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(&pool)
        .await
        .unwrap();
    let size: i64 = query_scalar("SELECT nar_size FROM path_info")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(size, 5);
}
