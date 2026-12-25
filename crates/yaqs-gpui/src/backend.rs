//! yaqs-core running on its own tokio runtime. GPUI has its own executor, and
//! the core needs tokio (UDP sockets, reqwest), so the two meet through a
//! channel: the poller's sink sends batches, the UI task receives them.

use futures::channel::mpsc;
use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use yaqs_core::{a2s, addr, discover, geo, history::History, master, poller, throttle::HostLimiter};

pub type Batch = Vec<Arc<poller::ServerResult>>;

pub struct Backend {
    rt: tokio::runtime::Runtime,
    pub poller: poller::Poller,
    pub history: Arc<History>,
    pub limiter: Arc<HostLimiter>,
    master: master::Client,
}

impl Backend {
    pub fn start(data_dir: &Path, query_rate: f64) -> (Arc<Backend>, mpsc::UnboundedReceiver<Batch>) {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("yaqs-net")
            .enable_all()
            .build()
            .expect("tokio runtime");
        let _guard = rt.enter();

        let geo = geo::Resolver::new();
        rt.spawn(geo.clone().run());

        let history = Arc::new(History::load(Some(data_dir.join("history.json"))));
        let saver = history.clone();
        rt.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(300)).await;
                saver.save();
            }
        });

        let limiter = Arc::new(HostLimiter::new(query_rate));
        let poller = poller::Poller::new(
            a2s::Client::new(Duration::from_millis(1500), 1),
            Some(geo),
            Some(history.clone()),
            limiter.clone(),
            poller::Config { min_interval: Duration::from_secs(1), max_inflight: 256, fail_threshold: 2 },
        );
        let (tx, rx) = mpsc::unbounded();
        let sink: poller::Sink = Arc::new(move |batch| {
            let _ = tx.unbounded_send(batch);
        });
        rt.spawn(poller.clone().run(sink));
        drop(_guard);

        (Arc::new(Backend { rt, poller, history, limiter, master: master::Client::new() }), rx)
    }

    /// Runs `fut` on the tokio runtime; the returned future can be awaited
    /// from GPUI's executor.
    pub fn on_tokio<T: Send + 'static>(
        &self,
        fut: impl Future<Output = Result<T, String>> + Send + 'static,
    ) -> impl Future<Output = Result<T, String>> + 'static {
        let handle = self.rt.spawn(fut);
        async move { handle.await.map_err(|e| e.to_string())? }
    }

    pub fn rules(&self, address: &str) -> impl Future<Output = Result<Vec<a2s::Rule>, String>> + 'static {
        let p = self.poller.clone();
        let address = address.to_string();
        self.on_tokio(async move {
            let a = addr::parse_addr(&address).ok_or("invalid address")?;
            p.rules(a).await.map_err(|e| e.to_string())
        })
    }

    /// What the Add dialog does: an ip:port, a hostname, or an IP to scan.
    pub fn discover(&self, input: String) -> impl Future<Output = Result<discover::Discovery, String>> + 'static {
        let limiter = self.limiter.clone();
        self.on_tokio(async move { Ok(discover::discover(input, limiter).await) })
    }

    pub fn browse(&self, key: String, filter: master::Filter) -> impl Future<Output = Result<Vec<master::Server>, String>> + 'static {
        let m = self.master.clone();
        self.on_tokio(async move { m.list(&key, &filter).await })
    }
}
