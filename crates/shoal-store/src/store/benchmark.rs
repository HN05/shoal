//! Opt-in storage benchmark: cargo test --release connection_setup -- --ignored --nocapture
//! and cargo test --release under_disk_load -- --ignored --nocapture
use super::*;
use crate::schema::migrate::migrate;
use shoal_core::outln;
use shoal_ids::space_ids::SpaceId;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
    time::Instant,
};

#[derive(Default)]
struct Metrics {
    opens: AtomicU64,
    setup_ns: AtomicU64,
    query_ns: AtomicU64,
    calls: AtomicU64,
}

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

#[derive(Clone)]
enum Backend {
    Fresh(PathBuf),
    Production(Store),
    Reuse(mpsc::SyncSender<Job>),
}

fn connect(path: &std::path::Path, metrics: &Metrics) -> Result<Connection> {
    let start = Instant::now();
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA foreign_keys=ON;")?;
    crate::journal::register(&db)?;
    metrics.opens.fetch_add(1, Ordering::Relaxed);
    metrics
        .setup_ns
        .fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
    Ok(db)
}

impl Backend {
    fn reuse(path: PathBuf, workers: usize, metrics: Arc<Metrics>) -> Self {
        let (sender, receiver) = mpsc::sync_channel::<Job>(128);
        let receiver = Arc::new(Mutex::new(receiver));
        for _ in 0..workers {
            let (path, receiver, metrics) = (path.clone(), receiver.clone(), metrics.clone());
            std::thread::spawn(move || {
                let mut db = connect(&path, &metrics).unwrap();
                loop {
                    let job = receiver.lock().unwrap().recv();
                    match job {
                        Ok(job) => job(&mut db),
                        Err(_) => break,
                    }
                }
            });
        }
        Self::Reuse(sender)
    }

    async fn run(
        &self,
        metrics: Arc<Metrics>,
        operation: impl FnOnce(&mut Connection) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        let setup_metrics = metrics.clone();
        let (send, receive) = tokio::sync::oneshot::channel();
        let job: Job = Box::new(move |db| {
            let start = Instant::now();
            let result = operation(db);
            metrics
                .query_ns
                .fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
            metrics.calls.fetch_add(1, Ordering::Relaxed);
            let _ = send.send(result);
        });
        match self {
            Self::Fresh(path) => {
                let path = path.clone();
                // The baseline: a fresh connection per operation, opened and
                // closed on the blocking pool.
                let metrics = setup_metrics;
                tokio::task::spawn_blocking(move || {
                    let mut db = connect(&path, &metrics).unwrap();
                    job(&mut db);
                })
                .await?;
            }
            Self::Production(store) => {
                store
                    .run(move |db| {
                        job(db);
                        Ok(())
                    })
                    .await?
            }
            Self::Reuse(sender) => sender
                .try_send(job)
                .map_err(|_| anyhow::anyhow!("benchmark queue full"))?,
        }
        receive.await?
    }
}

fn fixture(path: &std::path::Path, rows: usize) -> Result<()> {
    let mut db = Connection::open(path)?;
    migrate(&mut db, &[&crate::CORE])?;
    let tx = db.transaction()?;
    for row in 0..rows {
        let id = row.to_string();
        tx.execute(
            "INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,worktree_number) VALUES (?1,?1,?1,'ready','abc','/admin',(SELECT COALESCE(MAX(worktree_number),0)+1 FROM workspaces))",
            [&id],
        )?;
        tx.execute(
            "INSERT INTO spaces(id,repository_id,record,number) VALUES (?1,'repo',?2,?3)",
            rusqlite::params![
                id,
                crate::test_support::seeds::space_record(&id),
                row as i64 + 1
            ],
        )?;
    }
    tx.commit()?;
    Ok(())
}

async fn inspection(backend: &Backend, metrics: &Arc<Metrics>, id: SpaceId) -> Result<()> {
    let selector = id.clone();
    backend
        .run(metrics.clone(), move |db| {
            let found: SpaceId = db.query_row(
                "SELECT id FROM spaces JOIN workspaces USING(id) WHERE id=?1",
                [&selector],
                |row| row.get(0),
            )?;
            assert_eq!(found, selector);
            Ok(())
        })
        .await?;
    backend
        .run(metrics.clone(), |db| {
            let count: i64 = db.query_row("SELECT count(*) FROM threads", [], |r| r.get(0))?;
            assert_eq!(count, 0);
            Ok(())
        })
        .await
}

async fn recording(backend: &Backend, metrics: &Arc<Metrics>, id: SpaceId) -> Result<()> {
    for name in ["renamed", id.as_str()] {
        let (id, record) = (id.clone(), crate::test_support::seeds::space_record(name));
        backend
            .run(metrics.clone(), move |db| {
                let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                let updated = tx.execute(
                    "UPDATE spaces SET record=?2 WHERE id=?1",
                    rusqlite::params![id, record],
                )?;
                assert_eq!(updated, 1);
                tx.commit()?;
                Ok(())
            })
            .await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual release-mode measurement"]
async fn connection_setup() -> Result<()> {
    outln!(
        "backend,rows,clients,workload,opens,requests_per_s,p50_us,p95_us,p99_us,setup_us_per_call,query_us_per_call"
    );
    for rows in [4, 1000] {
        for clients in [1, 16] {
            for mixed in [false, true] {
                for workers in [0, 1, 4] {
                    let temp = tempfile::tempdir_in(std::env::current_dir()?)?;
                    let path = temp.path().join("state.db");
                    fixture(&path, rows)?;
                    let metrics = Arc::new(Metrics::default());
                    let backend = if workers == 0 {
                        Backend::Fresh(path)
                    } else if workers == 1 {
                        Backend::Production(Store::open(path, &[]).await?)
                    } else {
                        Backend::reuse(path, workers, metrics.clone())
                    };
                    let start = Instant::now();
                    let mut tasks = tokio::task::JoinSet::new();
                    for client in 0..clients {
                        let (backend, metrics) = (backend.clone(), metrics.clone());
                        tasks.spawn(async move {
                            let mut latencies = Vec::new();
                            for iteration in 0..200 {
                                let start = Instant::now();
                                let id = SpaceId::from((client % rows).to_string());
                                if mixed && iteration % 5 == 0 {
                                    recording(&backend, &metrics, id).await?;
                                } else {
                                    inspection(&backend, &metrics, id).await?;
                                }
                                latencies.push(start.elapsed().as_micros());
                            }
                            Ok::<_, anyhow::Error>(latencies)
                        });
                    }
                    let mut latencies = Vec::new();
                    while let Some(result) = tasks.join_next().await {
                        latencies.extend(result??);
                    }
                    let elapsed = start.elapsed().as_secs_f64();
                    latencies.sort_unstable();
                    let calls = metrics.calls.load(Ordering::Relaxed) as f64;
                    if let Backend::Production(store) = &backend {
                        metrics.opens.store(
                            store.worker.opens.load(Ordering::Relaxed),
                            Ordering::Relaxed,
                        );
                        store.shutdown().await;
                    }
                    outln!(
                        "{workers},{rows},{clients},{},{},{:.0},{},{},{},{:.2},{:.2}",
                        if mixed { "mixed" } else { "read" },
                        metrics.opens.load(Ordering::Relaxed),
                        latencies.len() as f64 / elapsed,
                        latencies[latencies.len() / 2],
                        latencies[latencies.len() * 95 / 100],
                        latencies[latencies.len() * 99 / 100],
                        metrics.setup_ns.load(Ordering::Relaxed) as f64 / calls / 1000.0,
                        metrics.query_ns.load(Ordering::Relaxed) as f64 / calls / 1000.0
                    );
                }
            }
        }
    }
    Ok(())
}

const DISK_WRITERS: usize = 4;
const LOADED_FOR: Duration = Duration::from_secs(20);

/// Writes and syncs files as builds do, until dropped.
struct DiskLoad {
    stop: Arc<AtomicBool>,
    writers: Vec<std::thread::JoinHandle<()>>,
}

impl DiskLoad {
    fn start(directory: &Path) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let writers = (0..DISK_WRITERS).map(|writer| {
            let (path, stop) = (directory.join(format!("load-{writer}")), stop.clone());
            std::thread::spawn(move || {
                let chunk = vec![writer as u8; 1 << 20];
                while !stop.load(Ordering::Relaxed) {
                    write_synced(&path, &chunk).expect("load the disk");
                }
            })
        });
        Self {
            writers: writers.collect(),
            stop,
        }
    }
}

fn write_synced(path: &Path, chunk: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut file = std::fs::File::create(path)?;
    for _ in 0..64 {
        file.write_all(chunk)?;
        file.sync_all()?;
    }
    Ok(())
}

impl Drop for DiskLoad {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for writer in self.writers.drain(..) {
            let _ = writer.join();
        }
    }
}

/// Each operation's queue wait and run time.
type Samples = Vec<(Duration, Duration)>;

async fn sampled<T>(
    samples: &mut Samples,
    operation: impl Future<Output = Result<T>>,
) -> Result<T> {
    let (result, tally) = profile::within(&None, operation).await;
    samples.push((tally.total(Kind::StoreQueue), tally.total(Kind::StoreRun)));
    result
}

fn report(name: &str, samples: &Samples) {
    let (queues, runs): (Vec<_>, Vec<_>) = samples.iter().copied().unzip();
    let totals = samples.iter().map(|(queue, run)| *queue + *run).collect();
    for (part, mut times) in [("queue", queues), ("run", runs), ("total", totals)] {
        times.sort_unstable();
        let at = |percent: usize| times[(times.len() - 1) * percent / 100].as_micros();
        outln!(
            "{name},{part},{},{},{},{},{}",
            times.len(),
            at(50),
            at(95),
            at(99),
            at(100)
        );
    }
}

/// Paced as a busy daemon's requests are, so the queue holds what a slow
/// operation holds up rather than a backlog.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "manual release-mode measurement"]
async fn under_disk_load() -> Result<()> {
    let temp = tempfile::tempdir_in(std::env::current_dir()?)?;
    let path = temp.path().join("state.db");
    let store = Store::open_with(path, &[], Syncs::Kept).await?;
    let _load = DiskLoad::start(temp.path());
    let end = Instant::now() + LOADED_FOR;
    let (mut writers, mut readers) = (tokio::task::JoinSet::new(), tokio::task::JoinSet::new());
    for _ in 0..4 {
        let writing = store.clone();
        writers.spawn(async move {
            let mut samples = Samples::new();
            while Instant::now() < end {
                let append = |tx: &Write<'_>| super::tests::append_event(tx, "benchmark");
                sampled(&mut samples, writing.write(append)).await?;
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Ok::<_, anyhow::Error>(samples)
        });
        let reading = store.clone();
        readers.spawn(async move {
            let mut samples = Samples::new();
            while Instant::now() < end {
                let newest = |read: &Read<'_>| crate::log::last_sequence(read);
                sampled(&mut samples, reading.read(newest)).await?;
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            Ok::<_, anyhow::Error>(samples)
        });
    }
    outln!("operation,part,count,p50_us,p95_us,p99_us,max_us");
    for (name, mut tasks) in [("write", writers), ("read", readers)] {
        let mut samples = Samples::new();
        while let Some(of_task) = tasks.join_next().await {
            samples.extend(of_task??);
        }
        report(name, &samples);
    }
    store.shutdown().await;
    Ok(())
}
