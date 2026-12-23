//! A SOCKS5 and HTTP CONNECT proxy on loopback for tests: it knows servers by names nobody else
//! can look up, so whatever reaches them went through it. Shared by the core's test and the
//! app's.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A proxy on 127.0.0.1 that takes SOCKS5 and HTTP CONNECT on one port, as the usual desktop
/// ones do, and knows where the test's names are.
pub struct TestProxy {
    pub port: u16,
    /// `socks5 imap.mail.test:993`, in the order asked.
    pub asked: Arc<Mutex<Vec<String>>>,
    pub task: tokio::task::JoinHandle<()>,
}

impl TestProxy {
    pub async fn start(routes: HashMap<String, u16>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (seen, routes) = (asked.clone(), Arc::new(routes));
        let task = tokio::spawn(async move {
            // Dropped with this task: stopping the proxy cuts its connections too.
            let mut connections = tokio::task::JoinSet::new();
            loop {
                let Ok((client, _)) = listener.accept().await else { return };
                connections.spawn(pass_on(client, seen.clone(), routes.clone()));
            }
        });
        Self { port, asked, task }
    }

    pub fn asked_for(&self, what: &str) -> usize {
        self.asked.lock().unwrap().iter().filter(|a| *a == what).count()
    }
}

async fn pass_on(mut client: TcpStream, asked: Arc<Mutex<Vec<String>>>, routes: Arc<HashMap<String, u16>>) -> std::io::Result<()> {
    let first = client.read_u8().await?;
    let (target, socks) = if first == 5 {
        let count = client.read_u8().await? as usize;
        let mut methods = vec![0; count];
        client.read_exact(&mut methods).await?;
        client.write_all(&[5, 0]).await?;
        let mut head = [0; 4];
        client.read_exact(&mut head).await?;
        assert_eq!(head, [5, 1, 0, 3], "the name is the proxy's to look up");
        let mut name = vec![0; client.read_u8().await? as usize];
        client.read_exact(&mut name).await?;
        (format!("{}:{}", String::from_utf8(name).unwrap(), client.read_u16().await?), true)
    } else {
        let mut head = vec![first];
        while !head.ends_with(b"\r\n\r\n") {
            head.push(client.read_u8().await?);
        }
        let head = String::from_utf8(head).unwrap();
        (head.split(' ').nth(1).unwrap().to_owned(), false)
    };
    asked.lock().unwrap().push(format!("{} {target}", if socks { "socks5" } else { "http" }));
    let Some(port) = routes.get(&target) else {
        let refusal: &[u8] = if socks { &[5, 4, 0, 1, 0, 0, 0, 0, 0, 0] } else { b"HTTP/1.1 502 Bad Gateway\r\n\r\n" };
        return client.write_all(refusal).await;
    };
    let mut server = TcpStream::connect(("127.0.0.1", *port)).await?;
    client.write_all(if socks { &[5, 0, 0, 1, 0, 0, 0, 0, 0, 0] } else { b"HTTP/1.1 200 Connection established\r\n\r\n" }).await?;
    tokio::io::copy_bidirectional(&mut client, &mut server).await.map(|_| ())
}
