//! Synthetic HTTP checks for the optional process; no accounts, database or game files.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use reqwest::{Client, Method, StatusCode};

const INDEX: &str = "/news-preview/index.xml";

struct Server {
    child: Child,
    addr: SocketAddr,
    output_reader: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.output_reader.take() {
            let _ = reader.join();
        }
    }
}

impl Server {
    async fn start() -> Self {
        let child = Command::new(env!("CARGO_BIN_EXE_mag-portal"))
            .env_clear()
            .args([
                "serve-news",
                "--listen",
                "127.0.0.1:0",
                "--index-path",
                INDEX,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut server = Self {
            child,
            addr: "127.0.0.1:0".parse().unwrap(),
            output_reader: None,
        };
        let output = server.child.stdout.take().unwrap();
        let (ready, address) = mpsc::channel();
        server.output_reader = Some(std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else {
                    break;
                };
                if let Some(bound) = line.strip_prefix("news-listening=") {
                    let _ = ready.send(bound.parse::<SocketAddr>());
                }
            }
        }));
        let bound = address.recv_timeout(Duration::from_secs(3));
        if bound.is_err() {
            drop(server);
            panic!("news process did not report its bound address");
        }
        server.addr = bound.unwrap().unwrap();
        assert!(server.addr.ip().is_loopback() && server.addr.port() != 0);
        let client = client();
        for _ in 0..100 {
            if let Some(status) = server.child.try_wait().unwrap() {
                let mut error = String::new();
                server
                    .child
                    .stderr
                    .take()
                    .unwrap()
                    .read_to_string(&mut error)
                    .unwrap();
                panic!("news process exited {status}: {error}");
            }
            if client
                .get(server.url("/healthz"))
                .send()
                .await
                .is_ok_and(|r| r.status() == 200)
            {
                return server;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("news process did not become ready");
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }
}

#[tokio::test]
async fn raw_request_target_fragment_is_normalized_by_the_http_stack() {
    // Characterize the upstream normalization limit: the client HTTP guard must
    // reject fragments before transport; an Axum parsed URI cannot recover them.
    let server = Server::start().await;
    let mut stream = TcpStream::connect(server.addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    write!(
        stream,
        "GET {INDEX}#upstream-fragment HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        server.addr
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.ends_with("<news format=\"1\"/>"), "{response}");
}

fn client() -> Client {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap()
}

#[test]
fn command_is_available_without_portal_credentials() {
    // Removing the explicit command, or making portal credentials global, breaks this.
    let output = Command::new(env!("CARGO_BIN_EXE_mag-portal"))
        .env_clear()
        .args(["serve-news", "--help"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("--index-path"));
}

#[test]
fn missing_or_noncanonical_index_path_fails_before_listening() {
    let oversized = format!("/{}/index.xml", "x".repeat(256));
    for path in [
        "",
        "index.xml",
        "/a//index.xml",
        "/../index.xml",
        "/a/{id}/index.xml",
        "/a/*rest/index.xml",
        "/%61/index.xml",
        "/a/index.xml?x=1",
        "/a/index.xml#x",
        "/a/index.xml/",
        "/healthz",
    ]
    .into_iter()
    .chain([oversized.as_str()])
    {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mag-portal"));
        command
            .env_clear()
            .args(["serve-news", "--listen", "not-a-listener"]);
        if !path.is_empty() {
            command.args(["--index-path", path]);
        }
        let output = command.output().unwrap();
        assert!(!output.status.success(), "accepted {path:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains("index-path") || error.contains("index path"),
            "{path:?}: {error}"
        );
        assert!(
            !error.contains("listening on"),
            "bound before validating {path:?}"
        );
    }
}

#[tokio::test]
async fn exact_index_is_real_xml_with_no_portal_or_database_configuration() {
    let server = Server::start().await;
    let response = client().get(server.url(INDEX)).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["content-type"],
        "application/xml; charset=utf-8"
    );
    assert_eq!(response.headers()["content-length"], "18");
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert!(response.headers().get("set-cookie").is_none());
    assert_eq!(
        response.bytes().await.unwrap().as_ref(),
        b"<news format=\"1\"/>"
    );
}

#[tokio::test]
async fn methods_queries_and_bodies_cannot_obtain_the_index() {
    let server = Server::start().await;
    let client = client();
    for method in [
        Method::HEAD,
        Method::POST,
        Method::PUT,
        Method::DELETE,
        Method::OPTIONS,
    ] {
        let response = client
            .request(method, server.url(INDEX))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(response.headers()["allow"], "GET");
    }
    for (case, request) in [
        client.get(server.url(&format!("{INDEX}?unexpected=1"))),
        client.get(server.url(&format!("{INDEX}?"))),
        client.get(server.url(INDEX)).body("unexpected"),
    ]
    .into_iter()
    .enumerate()
    {
        let response = request.send().await.unwrap();
        assert_eq!(
            response.status(),
            StatusCode::BAD_REQUEST,
            "request case {case}"
        );
        assert_ne!(
            response.bytes().await.unwrap().as_ref(),
            b"<news format=\"1\"/>"
        );
    }
    // Write the framing explicitly: a high-level client may remove chunked
    // encoding for an empty body before transmitting the request.
    let mut stream = TcpStream::connect(server.addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    write!(stream, "GET {INDEX} HTTP/1.1\r\nHost: {}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n0\r\n\r\n", server.addr).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 400"), "{response}");
}

#[tokio::test]
async fn aliases_and_unrelated_portal_paths_do_not_redirect_or_serve_content() {
    let server = Server::start().await;
    let client = client();
    for path in [
        "/",
        "/index.xml",
        "/news-preview/index.xml/",
        "/news-preview/%69ndex.xml",
        "/news%2dpreview/index.xml",
        "/auth/google",
        "/admin",
        "/api/v1/link/start",
    ] {
        let response = client.get(server.url(path)).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        assert!(response.headers().get("location").is_none());
    }
}

#[tokio::test]
async fn stalled_advertised_body_is_rejected_within_a_bounded_time() {
    let server = Server::start().await;
    let mut stream = TcpStream::connect(server.addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let started = Instant::now();
    write!(
        stream,
        "GET {INDEX} HTTP/1.1\r\nHost: {}\r\nContent-Length: 1\r\nConnection: close\r\n\r\n",
        server.addr
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 400"), "{response}");
    assert!(started.elapsed() < Duration::from_secs(4));
}
