//! The tests' picture server on its own, for checking the reader by hand and measuring its
//! memory: serves the paths listed in tests/support/server.rs on 127.0.0.1 (HTTPS, with a
//! certificate authority made for this run) until stopped, and writes that authority's
//! certificate to the file named as the first argument. Nothing leaves the machine.
//!
//! ```sh
//! cargo run --release -p waftmail-remote-images --example fixture_server -- target/probe-ca.pem
//! # then, in a build with the `test-roots` feature:
//! SSL_CERT_FILE=target/probe-ca.pem WAFT_PROBE_IMAGES=https://127.0.0.1:<port> \
//!     waftmail-native --select t01 --demo thread-images-memory:50
//! ```

#[path = "../tests/support/server.rs"]
#[allow(dead_code)]
mod server;

#[tokio::main]
async fn main() {
    let ca = std::env::args().nth(1).expect("usage: fixture_server <ca-pem-out>");
    let server = server::ImageServer::start().await;
    std::fs::write(&ca, &server.ca_pem).expect("write the certificate");
    println!("https://{}", server.addr);
    tokio::signal::ctrl_c().await.ok();
    println!("{} requests", server.seen().len());
}
