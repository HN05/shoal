pub use shoal_http::test_support::{Received, Reply, Server};

pub fn together(parts: usize) -> impl Fn() -> bool + Send + Sync {
    let arrivals = std::sync::Arc::new((std::sync::Mutex::new(0), std::sync::Condvar::new()));
    move || {
        let (count, arrived) = &*arrivals;
        let mut count = count.lock().unwrap();
        *count += 1;
        arrived.notify_all();
        let guard = std::time::Duration::from_secs(60);
        let wait = arrived.wait_timeout_while(count, guard, |count| *count < parts);
        !wait.unwrap().1.timed_out()
    }
}

pub fn repo_on(
    server: &Server,
    kind: shoal_forge_types::backends::ForgeKind,
    path: &str,
) -> shoal_forge_types::ForgeRepo {
    let mut repo = shoal_forge_types::ForgeRepo::host(&server.host, "http", kind);
    repo.path = path.into();
    repo
}

pub struct Fixed(pub &'static str);

impl shoal_forge_types::transport::account::Token for Fixed {
    fn fetch(&self) -> futures_util::future::BoxFuture<'_, anyhow::Result<String>> {
        Box::pin(async move { Ok(self.0.to_owned()) })
    }
}

pub fn client() -> shoal_http::Client {
    shoal_http::Client::new(&shoal_http::Proxies::default()).unwrap()
}

pub fn agent_on(server: &Server, token: &'static str) -> crate::transport::account::Account {
    let mut logins = shoal_forge_types::transport::account::Logins::default();
    logins.insert(
        &server.host,
        shoal_forge_types::transport::account::Login {
            token: Box::new(Fixed(token)),
            email: None,
        },
    );
    crate::transport::account::Account::agent(logins, Default::default(), client())
}
