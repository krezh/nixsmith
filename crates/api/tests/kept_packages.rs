mod support;

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_compression::tokio::write::XzEncoder;
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use bytes::Bytes;
use futures::{StreamExt, TryStreamExt, stream};
use nixsmith_cache::{KeepError, Keeper, SigningKey, Upstream, UpstreamClient};
use nixsmith_core::{PathInfo, Sha256Hash};
use nixsmith_store::{Database, KeptPackage, ObjectStorage};
use object_store::memory::InMemory;
use sha2::{Digest, Sha256};
use sqlx::{ConnectOptions, PgPool, query, query_scalar};
use support::{LIBRARY, PROGRAM, compress};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};

const MIB: usize = 1024 * 1024;
const LONG: Duration = Duration::from_secs(30);

/// Something that starts like a NAR, and that neither compresses nor repeats.
fn nar(size: usize) -> Vec<u8> {
    let mut nar = b"\x0d\0\0\0\0\0\0\0nix-archive-1\0\0\0".to_vec();
    let mut number: u64 = 88_172_645_463_325_252;
    while nar.len() < size {
        number ^= number << 13;
        number ^= number >> 7;
        number ^= number << 17;
        nar.extend(number.to_le_bytes());
    }
    nar
}

/// An upstream cache. It holds back the second half of each file until it is told to send it.
struct Cache {
    url: String,
    key: SigningKey,
    nar_infos: Mutex<HashMap<String, String>>,
    files: Mutex<HashMap<String, Vec<u8>>>,
    downloads: AtomicUsize,
    second_halves: Semaphore,
}

impl Cache {
    async fn start() -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cache = Arc::new(Self {
            url: format!("http://{}", listener.local_addr().unwrap()),
            key: SigningKey::generate("upstream-1").unwrap(),
            nar_infos: Mutex::default(),
            files: Mutex::default(),
            downloads: AtomicUsize::new(0),
            second_halves: Semaphore::new(0),
        });
        let router = Router::new()
            .route("/{file}", get(nar_info))
            .route("/nar/{file}", get(file))
            .with_state(cache.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });
        cache
    }

    fn upstream(&self) -> Upstream {
        Upstream {
            url: self.url.clone(),
            public_keys: vec![self.key.public()],
        }
    }

    /// Serves `file` for a path that is signed with the contents `nar`.
    fn add(&self, path: &str, nar: &[u8], compression: &str, file: Vec<u8>) {
        let info = PathInfo {
            path: path.parse().unwrap(),
            nar_hash: Sha256Hash(Sha256::digest(nar).into()),
            nar_size: nar.len() as u64,
            references: vec![LIBRARY.parse().unwrap()],
            ca: None,
        };
        let text = format!(
            "StorePath: /nix/store/{path}\nURL: nar/{path}\nCompression: {compression}\n\
             NarHash: {}\nNarSize: {}\nReferences: {LIBRARY}\nSig: {}\n",
            info.nar_hash,
            info.nar_size,
            self.key.sign(&info),
        );
        let name = format!("{}.narinfo", info.path.hash());
        self.nar_infos.lock().unwrap().insert(name, text);
        self.files.lock().unwrap().insert(path.into(), file);
    }

    fn change_nar_info(&self, path: &str, from: &str, to: &str) {
        let name = format!("{}.narinfo", &path[..32]);
        let mut all = self.nar_infos.lock().unwrap();
        let text = all.get_mut(&name).unwrap();
        *text = text.replace(from, to);
    }

    fn send_second_halves(&self) {
        self.second_halves.add_permits(100);
    }

    fn downloads(&self) -> usize {
        self.downloads.load(Ordering::Relaxed)
    }
}

async fn nar_info(State(cache): State<Arc<Cache>>, Path(file): Path<String>) -> Response {
    let found = cache.nar_infos.lock().unwrap().get(&file).cloned();
    found.ok_or(StatusCode::NOT_FOUND).into_response()
}

async fn file(State(cache): State<Arc<Cache>>, Path(file): Path<String>) -> Response {
    let Some(mut first) = cache.files.lock().unwrap().get(&file).cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    cache.downloads.fetch_add(1, Ordering::Relaxed);
    let second = first.split_off(first.len() / 2);
    let first = stream::iter([Ok::<_, io::Error>(Bytes::from(first))]);
    let second = stream::once(async move {
        cache.second_halves.acquire().await.unwrap().forget();
        Ok(Bytes::from(second))
    });
    Body::from_stream(first.chain(second)).into_response()
}

struct Setup {
    pool: PgPool,
    database: Database,
    storage: ObjectStorage,
    upstream: Arc<Cache>,
}

impl Setup {
    async fn new(pool: PgPool) -> Self {
        let url = pool.connect_options().to_url_lossy().to_string();
        let database = Database::connect(&url).await.unwrap();
        Self {
            pool,
            database,
            storage: ObjectStorage::new(Arc::new(InMemory::new())),
            upstream: Cache::start().await,
        }
    }

    /// Another replica of the server.
    fn keeper(&self) -> Keeper {
        let client = UpstreamClient::new(self.database.clone()).unwrap();
        let keeper = Keeper::new(self.database.clone(), self.storage.clone(), client).unwrap();
        let listening = keeper.clone();
        tokio::spawn(async move { listening.listen().await });
        keeper
    }

    async fn find(&self, keeper: &Keeper, path: &str) -> Option<KeptPackage> {
        let upstreams = [self.upstream.upstream()];
        keeper.find(&upstreams, &path[..32]).await.unwrap()
    }

    /// Waits until the program is kept.
    async fn kept(&self, keeper: &Keeper) -> KeptPackage {
        let wait = async {
            loop {
                let found = self.find(keeper, PROGRAM).await.unwrap();
                if found.file.is_some() {
                    return found;
                }
                sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(LONG, wait).await.unwrap()
    }
}

async fn read(keeper: &Keeper, package: KeptPackage) -> Result<Vec<u8>, KeepError> {
    let parts: Vec<Bytes> = timeout(LONG, keeper.read(package).try_collect())
        .await
        .expect("it ends")?;
    Ok(zstd::decode_all(parts.concat().as_slice()).unwrap())
}

#[sqlx::test(migrations = false)]
async fn a_package_is_downloaded_once_for_everyone(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let contents = nar(24 * MIB);
    let upstream = &setup.upstream;
    upstream.add(PROGRAM, &contents, "zstd", compress(&contents).await);
    let replicas = [setup.keeper(), setup.keeper()];

    let mut readers = Vec::new();
    for keeper in replicas.iter().chain(&replicas) {
        let found = setup.find(keeper, PROGRAM).await.unwrap();
        assert!(
            upstream
                .key
                .public()
                .verifies(&found.package.info, &found.package.signatures[0])
        );
        assert_eq!(found.file, None);
        readers.push(Box::pin(keeper.read(found)));
    }
    // Everyone gets the first part before the upstream cache has sent the rest.
    let first = readers.iter_mut().map(|reader| reader.next());
    let first = timeout(LONG, futures::future::join_all(first))
        .await
        .unwrap();
    upstream.send_second_halves();
    for (first, rest) in first.into_iter().zip(readers) {
        let mut all = first.unwrap().unwrap().to_vec();
        let rest: Vec<Bytes> = timeout(LONG, rest.try_collect()).await.unwrap().unwrap();
        all.extend(rest.concat());
        assert!(zstd::decode_all(all.as_slice()).unwrap() == contents);
    }

    let found = setup.find(&replicas[1], PROGRAM).await.unwrap();
    let (_, size) = found.file.unwrap();
    assert!(size > 20 * MIB as u64);
    assert!(read(&replicas[1], found).await.unwrap() == contents);
    assert_eq!(upstream.downloads(), 1);
}

#[sqlx::test(migrations = false)]
async fn a_download_goes_on_when_nobody_waits_any_more(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let contents = nar(12 * MIB);
    let upstream = &setup.upstream;
    upstream.add(PROGRAM, &contents, "zstd", compress(&contents).await);
    let keeper = setup.keeper();
    let found = setup.find(&keeper, PROGRAM).await.unwrap();
    let mut reader = Box::pin(keeper.read(found));
    timeout(LONG, reader.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    drop(reader);
    upstream.send_second_halves();
    let found = setup.kept(&keeper).await;
    assert!(read(&keeper, found).await.unwrap() == contents);
    assert_eq!(upstream.downloads(), 1);

    // In no cache, but still needed.
    query("UPDATE objects SET last_needed_at = now() - interval '3 days'")
        .execute(&setup.pool)
        .await
        .unwrap();
    assert_eq!(setup.database.delete_unused_objects().await.unwrap(), 0);
}

#[sqlx::test(migrations = false)]
async fn usual_compressions_work(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let contents = nar(MIB);
    let mut xz = XzEncoder::new(Vec::new());
    xz.write_all(&contents).await.unwrap();
    xz.shutdown().await.unwrap();
    // Nixsmith's own files are several zstd files in a row.
    let (one, two) = contents.split_at(MIB / 2);
    let parts = [compress(one).await, compress(two).await].concat();
    let upstream = &setup.upstream;
    upstream.send_second_halves();
    upstream.add(PROGRAM, &contents, "xz", xz.into_inner());
    upstream.add(LIBRARY, &contents, "zstd", parts);
    let keeper = setup.keeper();
    for path in [PROGRAM, LIBRARY] {
        let found = setup.find(&keeper, path).await.unwrap();
        assert!(read(&keeper, found).await.unwrap() == contents, "{path}");
    }
}

#[sqlx::test(migrations = false)]
async fn what_differs_from_the_signature_is_not_kept(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let signed = nar(MIB);
    let mut changed = signed.clone();
    *changed.last_mut().unwrap() ^= 1;
    let too_long = [signed.clone(), nar(MIB)].concat();
    let too_short = signed[..MIB / 2].to_vec();
    let something_else = b"a page that only the server can see".repeat(10);
    let upstream = &setup.upstream;
    upstream.send_second_halves();
    let keeper = setup.keeper();
    for file in [changed, too_long, too_short, something_else] {
        upstream.add(PROGRAM, &signed, "none", file);
        let found = setup.find(&keeper, PROGRAM).await.unwrap();
        let id = found.id;
        assert!(read(&keeper, found).await.is_err());
        // Nix then asks the upstream cache itself.
        let upstreams = [upstream.upstream()];
        assert_eq!(keeper.package(&upstreams, id).await.unwrap(), None);
    }
    let objects: i64 = query_scalar("SELECT count(*) FROM objects")
        .fetch_one(&setup.pool)
        .await
        .unwrap();
    assert_eq!(objects, 0);
}

#[sqlx::test(migrations = false)]
async fn only_what_is_signed_and_at_the_upstream_cache_is_found(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let contents = nar(MIB);
    let upstream = &setup.upstream;
    let keeper = setup.keeper();
    assert_eq!(setup.find(&keeper, PROGRAM).await, None);
    for (from, to) in [
        ("URL: nar/", "URL: https://other.example/nar/"),
        ("Compression: none", "Compression: unknown"),
        ("NarSize: ", "NarSize: 1"),
    ] {
        upstream.add(PROGRAM, &contents, "none", contents.clone());
        upstream.change_nar_info(PROGRAM, from, to);
        assert_eq!(setup.find(&keeper, PROGRAM).await, None, "{to}");
    }

    upstream.add(PROGRAM, &contents, "none", contents.clone());
    let found = setup.find(&keeper, PROGRAM).await.unwrap();
    // Nobody else gets it, also not with the same address and another key.
    let mut other = upstream.upstream();
    other.public_keys = vec![SigningKey::generate("upstream-1").unwrap().public()];
    let others = [other];
    assert_eq!(keeper.find(&others, &PROGRAM[..32]).await.unwrap(), None);
    assert_eq!(keeper.package(&others, found.id).await.unwrap(), None);
}

#[sqlx::test(migrations = false)]
async fn another_server_starts_again_after_one_disappeared(pool: PgPool) {
    let setup = Setup::new(pool).await;
    let contents = nar(12 * MIB);
    let upstream = &setup.upstream;
    upstream.add(PROGRAM, &contents, "zstd", compress(&contents).await);
    let keeper = setup.keeper();
    let database = &setup.database;
    let found = setup.find(&keeper, PROGRAM).await.unwrap();
    let mut reader = Box::pin(keeper.read(found.clone()));
    let first = timeout(LONG, reader.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(database.begin_download(found.id).await.unwrap(), None);

    query("UPDATE kept_downloads SET renewed_at = now() - interval '2 minutes'")
        .execute(&setup.pool)
        .await
        .unwrap();
    // The first one still waits for its second half, and may not add anything to the new one.
    let other = setup.keeper();
    let second = tokio::spawn(async move { read(&other, found).await });
    let started_again = async {
        while upstream.downloads() < 2 {
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(LONG, started_again).await.unwrap();
    upstream.send_second_halves();
    assert!(second.await.unwrap().unwrap() == contents);
    let rest: Vec<Bytes> = timeout(LONG, reader.try_collect()).await.unwrap().unwrap();
    let all = [first.to_vec(), rest.concat()].concat();
    assert!(zstd::decode_all(all.as_slice()).unwrap() == contents);
    setup.kept(&keeper).await;
}
